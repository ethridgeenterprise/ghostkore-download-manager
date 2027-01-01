use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use indicatif::{ProgressBar, ProgressStyle};
use reqwest::header::{ACCEPT_ENCODING, CONTENT_RANGE, ETAG, IF_RANGE, RANGE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tokio::fs::{self, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;

pub struct TransferProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub speed: f64,
}

pub struct DownloadReport {
    pub bytes: u64,
    pub sha256: String,
    pub partial_remaining: bool,
}

#[derive(Serialize, Deserialize)]
struct ResumeState {
    source_hash: String,
    effective_hash: String,
    etag: String,
    total: u64,
}

struct DownloadLock(PathBuf);

impl Drop for DownloadLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn suffix(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(ending);
    PathBuf::from(name)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn fingerprint(value: &str) -> String {
    hex(&Sha256::digest(value.as_bytes()))
}

fn is_strong_etag(value: &str) -> bool {
    value.len() >= 2 && value.starts_with('"') && value.ends_with('"')
}

fn parse_range(value: &str) -> Option<(u64, u64, u64)> {
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;

    let (start, end) = range.split_once('-')?;

    Some((start.parse().ok()?, end.parse().ok()?, total.parse().ok()?))
}

async fn wait_for_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn retry(cancel: &AtomicBool, retries: &mut u32, reason: &str) -> Result<()> {
    if *retries >= 2 {
        bail!("Retry limit reached: {reason}");
    }

    *retries += 1;

    tokio::select! {
        biased;
        _ = wait_for_cancel(cancel) => {
            bail!("Download cancelled");
        }
        _ = tokio::time::sleep(
            Duration::from_secs(*retries as u64)
        ) => {}
    }

    Ok(())
}

pub async fn download_controlled<F>(
    source: &str,
    destination: &Path,
    cancel: Arc<AtomicBool>,
    mut update: F,
) -> Result<DownloadReport>
where
    F: FnMut(TransferProgress),
{
    let url = Url::parse(source).context("Invalid URL")?;

    if !matches!(url.scheme(), "http" | "https") {
        bail!("Only HTTP and HTTPS are supported");
    }

    let partial = suffix(destination, ".part");
    let metadata = suffix(destination, ".part.json");
    let lock_path = suffix(destination, ".part.lock");

    // Prevent two GhostKore transfers writing the same file.
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path)
        .context("Destination is locked or unavailable")?;

    let _lock = DownloadLock(lock_path);

    if fs::try_exists(destination).await? {
        bail!("Destination already exists");
    }

    let source_hash = fingerprint(url.as_str());

    let mut state: Option<ResumeState> = None;
    let mut downloaded = 0u64;

    if fs::try_exists(&partial).await? {
        let info = fs::symlink_metadata(&partial).await?;

        if !info.is_file() {
            bail!("Partial download is not a regular file");
        }

        let saved: ResumeState = serde_json::from_slice(
            &fs::read(&metadata)
                .await
                .context("Partial file has no safe resume metadata")?,
        )?;

        if saved.source_hash != source_hash
            || !is_strong_etag(&saved.etag)
            || info.len() > saved.total
        {
            bail!("Partial file cannot be safely resumed");
        }

        downloaded = info.len();
        state = Some(saved);
    } else if fs::try_exists(&metadata).await? {
        bail!("Unexpected existing partial metadata");
    }

    let initial_bytes = downloaded;
    let start = Instant::now();
    let mut retries = 0u32;

    let client = reqwest::Client::builder()
        .user_agent("GhostKore-Download-Manager/0.1.0-alpha.1")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .build()?;

    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("Download cancelled");
        }

        let resuming = state.is_some();

        if let Some(saved) = &state {
            if downloaded == saved.total {
                break;
            }
        }

        let mut request = client.get(url.clone()).header(ACCEPT_ENCODING, "identity");

        if let Some(saved) = &state {
            request = request
                .header(RANGE, format!("bytes={downloaded}-"))
                .header(IF_RANGE, saved.etag.as_str());
        }

        let response = tokio::select! {
            biased;
            _ = wait_for_cancel(&cancel) => {
                bail!("Download cancelled");
            }
            response = request.send() => response
        };

        let response = match response {
            Ok(response) => response,
            Err(error) => {
                if error.is_connect() || error.is_timeout() {
                    retry(&cancel, &mut retries, &error.to_string()).await?;
                    continue;
                }
                return Err(error.into());
            }
        };

        let total;

        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);

        let effective_hash = fingerprint(response.url().as_str());

        let mut file;

        if resuming {
            let saved = state.as_ref().unwrap();

            let range = response
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_range);

            if response.status() != reqwest::StatusCode::PARTIAL_CONTENT
                || etag.as_deref() != Some(saved.etag.as_str())
                || effective_hash != saved.effective_hash
                || range != Some((downloaded, saved.total - 1, saved.total))
            {
                bail!(
                    "Server refused safe resume. \
                     Partial file preserved."
                );
            }

            total = Some(saved.total);

            if let Some(length) = response.content_length() {
                if length != saved.total - downloaded {
                    bail!("Incorrect resume response length");
                }
            }

            file = OpenOptions::new().append(true).open(&partial).await?;

            if file.metadata().await?.len() != downloaded {
                bail!("Partial file changed unexpectedly");
            }
        } else {
            let response_status = response.status();

            if response_status != reqwest::StatusCode::OK {
                bail!("HTTP error: {response_status}");
            }

            total = response.content_length();

            file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&partial)
                .await?;

            if let (Some(length), Some(tag)) = (total, etag) {
                if is_strong_etag(&tag) {
                    let saved = ResumeState {
                        source_hash: source_hash.clone(),
                        effective_hash,
                        etag: tag,
                        total: length,
                    };

                    let mut meta_file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&metadata)
                        .await?;

                    meta_file.write_all(&serde_json::to_vec(&saved)?).await?;

                    meta_file.sync_all().await?;
                    state = Some(saved);
                }
            }
        }

        update(TransferProgress {
            downloaded,
            total,
            speed: 0.0,
        });

        let mut stream = response.bytes_stream();
        let mut last_update = Instant::now();
        let mut interrupted = None;

        loop {
            let next = tokio::select! {
                biased;
                _ = wait_for_cancel(&cancel) => {
                    file.flush().await?;
                    bail!("Download cancelled");
                }
                next = stream.next() => next
            };

            match next {
                Some(Ok(chunk)) => {
                    let new_size = downloaded + chunk.len() as u64;

                    if total.is_some_and(|limit| new_size > limit) {
                        bail!("Server sent unexpected extra bytes");
                    }

                    file.write_all(&chunk).await?;
                    downloaded = new_size;

                    if last_update.elapsed() >= Duration::from_millis(100) {
                        update(TransferProgress {
                            downloaded,
                            total,
                            speed: (downloaded - initial_bytes) as f64
                                / start.elapsed().as_secs_f64().max(0.001),
                        });

                        last_update = Instant::now();
                    }
                }
                Some(Err(error)) => {
                    interrupted = Some(error.to_string());
                    break;
                }
                None => break,
            }
        }

        file.flush().await?;
        file.sync_all().await?;
        drop(file);

        if total.is_some_and(|expected| downloaded != expected) {
            interrupted.get_or_insert("Incomplete transfer".into());
        }

        if let Some(reason) = interrupted {
            if state.is_none() {
                bail!(
                    "Transfer interrupted. Server does not provide \
                     safe resume metadata. Partial file preserved."
                );
            }

            retry(&cancel, &mut retries, &reason).await?;
            continue;
        }

        break;
    }

    // Calculate the checksum of the complete file on disk,
    // including any bytes recovered from previous sessions.
    let mut file = fs::File::open(&partial).await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 128 * 1024];

    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("Download cancelled");
        }

        let n = file.read(&mut buffer).await?;

        if n == 0 {
            break;
        }

        hasher.update(&buffer[..n]);
    }

    drop(file);

    if cancel.load(Ordering::Relaxed) {
        bail!("Download cancelled");
    }

    let checksum = hex(&hasher.finalize());

    // Never overwrite an existing completed file.
    fs::hard_link(&partial, destination).await?;

    let mut partial_remaining = fs::remove_file(&partial).await.is_err();

    if state.is_some() && !partial_remaining {
        partial_remaining = fs::remove_file(&metadata).await.is_err();
    }

    Ok(DownloadReport {
        bytes: downloaded,
        sha256: checksum,
        partial_remaining,
    })
}

pub async fn download_with_progress<F>(
    source: &str,
    destination: &Path,
    update: F,
) -> Result<DownloadReport>
where
    F: FnMut(TransferProgress),
{
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();

    let handler = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal.store(true, Ordering::Relaxed);
        }
    });

    let result = download_controlled(source, destination, cancel, update).await;

    handler.abort();
    result
}

pub async fn download(source: &str, destination: &Path) -> Result<()> {
    let mut bar: Option<ProgressBar> = None;

    let result = download_with_progress(source, destination, |p| {
        let progress = bar.get_or_insert_with(|| {
            let pb = match p.total {
                Some(n) => ProgressBar::new(n),
                None => ProgressBar::new_spinner(),
            };

            if let Ok(style) = ProgressStyle::with_template(
                "{spinner:.cyan} [{bar:35.cyan/blue}] \
                 {bytes}/{total_bytes} {bytes_per_sec} ETA {eta}",
            ) {
                pb.set_style(style);
            }

            pb
        });

        progress.set_position(p.downloaded);
    })
    .await;

    if let Some(progress) = bar {
        progress.finish_and_clear();
    }

    let report = result?;

    println!("Download complete!");
    println!("File: {}", destination.display());
    println!("Size: {} bytes", report.bytes);
    println!("SHA-256: {}", report.sha256);

    if report.partial_remaining {
        println!("Warning: partial file cleanup required.");
    }

    Ok(())
}

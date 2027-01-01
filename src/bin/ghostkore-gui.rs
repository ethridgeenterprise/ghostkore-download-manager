use download_manager::engine::downloader::{DownloadReport, TransferProgress, download_controlled};
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

enum Event {
    Progress(TransferProgress),
    Finished(Result<DownloadReport, String>),
}

fn human_size(bytes: f64) -> String {
    if bytes >= 1073741824.0 {
        format!("{:.2} GiB", bytes / 1073741824.0)
    } else if bytes >= 1048576.0 {
        format!("{:.2} MiB", bytes / 1048576.0)
    } else if bytes >= 1024.0 {
        format!("{:.2} KiB", bytes / 1024.0)
    } else {
        format!("{:.0} B", bytes)
    }
}

fn destination_path(source: &str, value: &str) -> Result<PathBuf, String> {
    let url = url::Url::parse(source).map_err(|_| "Invalid download URL".to_string())?;

    if !matches!(url.scheme(), "http" | "https") {
        return Err("Only HTTP and HTTPS are supported".into());
    }

    if value.trim().is_empty() {
        return Err("Choose a destination".into());
    }

    let path = PathBuf::from(value);

    if path.is_dir() || value.ends_with('/') {
        if !path.is_dir() {
            return Err("Destination folder does not exist".into());
        }

        let filename = url
            .path_segments()
            .and_then(|parts| parts.filter(|p| !p.is_empty()).last())
            .filter(|p| *p != "." && *p != "..")
            .unwrap_or("download.bin");

        Ok(path.join(filename))
    } else {
        Ok(path)
    }
}

fn main() {
    let app = gtk::Application::builder()
        .application_id("com.ghostkore.downloadmanager")
        .build();

    app.connect_activate(build_ui);
    app.run();
}

fn build_ui(app: &gtk::Application) {
    let css = gtk::CssProvider::new();

    css.load_from_data(
        r#"
        window {
            background: #10171c;
            color: #dce5e8;
        }

        .brand {
            font-size: 30px;
            font-weight: 800;
            letter-spacing: 4px;
            color: #e4ebed;
        }

        .subtitle {
            color: #43c7bc;
            letter-spacing: 3px;
        }

        entry {
            background: #080e13;
            color: #dce5e8;
            border: 1px solid #425259;
            border-radius: 7px;
            padding: 10px;
        }

        button {
            background: #194c49;
            color: #c2fff8;
            border: 1px solid #43c7bc;
            border-radius: 6px;
            padding: 9px;
        }

        button:hover {
            background: #246b65;
        }

        button:disabled {
            opacity: 0.5;
        }

        progressbar trough {
            background: #28353c;
            min-height: 12px;
            border-radius: 6px;
        }

        progressbar progress {
            background: #43c7bc;
            min-height: 12px;
            border-radius: 6px;
        }

        .panel {
            background: #0b1217;
            border: 1px solid #35454c;
            border-radius: 8px;
            padding: 18px;
        }

        .muted {
            color: #93a4ab;
            font-size: 12px;
        }
    "#,
    );

    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().unwrap(),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("GhostKore Download Manager")
        .default_width(800)
        .default_height(460)
        .build();

    let root = gtk::Box::new(gtk::Orientation::Vertical, 16);

    root.set_margin_top(24);
    root.set_margin_bottom(24);
    root.set_margin_start(24);
    root.set_margin_end(24);

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let branding = gtk::Box::new(gtk::Orientation::Vertical, 2);
    branding.set_hexpand(true);

    let title = gtk::Label::new(Some("GHOSTKORE"));
    title.add_css_class("brand");
    title.set_xalign(0.0);

    let subtitle = gtk::Label::new(Some("DOWNLOAD MANAGER"));
    subtitle.add_css_class("subtitle");
    subtitle.set_xalign(0.0);

    branding.append(&title);
    branding.append(&subtitle);

    // Mechanical gear rendered using Cairo.
    let angle = Rc::new(Cell::new(0.0f64));
    let active = Rc::new(Cell::new(false));

    let gear = gtk::DrawingArea::new();
    gear.set_content_width(90);
    gear.set_content_height(90);

    let draw_angle = angle.clone();
    let draw_active = active.clone();

    gear.set_draw_func(move |_, cr, width, height| {
        let scale = f64::from(width.min(height)) / 260.0;

        cr.translate(width as f64 / 2.0, height as f64 / 2.0);
        cr.scale(scale, scale);
        cr.rotate(draw_angle.get());

        let offsets = [0.0, 0.16, 0.25, 0.65, 0.74, 0.9];
        let radii = [94.0, 94.0, 112.0, 112.0, 94.0, 94.0];

        for i in 0..16 {
            for j in 0..6 {
                let a = (i as f64 + offsets[j]) * std::f64::consts::PI / 8.0;

                let x = radii[j] * a.cos();
                let y = radii[j] * a.sin();

                if i == 0 && j == 0 {
                    cr.move_to(x, y);
                } else {
                    cr.line_to(x, y);
                }
            }
        }

        cr.close_path();
        cr.set_source_rgb(0.29, 0.33, 0.35);
        let _ = cr.fill_preserve();

        cr.set_source_rgb(0.53, 0.58, 0.60);
        cr.set_line_width(2.0);
        let _ = cr.stroke();

        cr.arc(0.0, 0.0, 81.0, 0.0, std::f64::consts::TAU);
        cr.set_source_rgb(0.07, 0.10, 0.12);
        let _ = cr.fill();

        for i in 0..6 {
            let _ = cr.save();
            cr.rotate(i as f64 * std::f64::consts::TAU / 6.0);
            cr.rectangle(-12.0, -79.0, 24.0, 50.0);
            cr.set_source_rgb(0.34, 0.39, 0.41);
            let _ = cr.fill();
            let _ = cr.restore();
        }

        cr.arc(0.0, 0.0, 35.0, 0.0, std::f64::consts::TAU);
        cr.set_source_rgb(0.23, 0.27, 0.29);
        let _ = cr.fill();

        cr.arc(0.0, 0.0, 23.0, 0.0, std::f64::consts::TAU);
        cr.set_source_rgb(0.04, 0.07, 0.09);
        let _ = cr.fill();

        cr.arc(0.0, 0.0, 81.0, 0.0, std::f64::consts::TAU);

        if draw_active.get() {
            cr.set_source_rgb(0.20, 0.88, 0.78);
            cr.set_line_width(4.0);
        } else {
            cr.set_source_rgb(0.21, 0.34, 0.35);
            cr.set_line_width(2.0);
        }

        let _ = cr.stroke();
    });

    header.append(&branding);
    header.append(&gear);

    let url = gtk::Entry::builder()
        .placeholder_text("Paste download URL here...")
        .hexpand(true)
        .build();

    let destination = gtk::Entry::builder()
        .placeholder_text("Destination folder or file")
        .hexpand(true)
        .build();

    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    destination.set_text(&format!("{home}/Downloads/"));

    let browse = gtk::Button::with_label("Browse");
    let download = gtk::Button::with_label("Download");

    let cancel = gtk::Button::with_label("Cancel");
    cancel.set_sensitive(false);

    let cancel_token = Arc::new(AtomicBool::new(false));
    let cancel_signal = cancel_token.clone();

    cancel.connect_clicked(move |button| {
        cancel_signal.store(true, Ordering::Relaxed);
        button.set_sensitive(false);
    });

    let chooser = gtk::FileChooserNative::new(
        Some("Choose destination folder"),
        Some(&window),
        gtk::FileChooserAction::SelectFolder,
        Some("Select"),
        Some("Cancel"),
    );

    let folder_entry = destination.clone();

    chooser.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Accept {
            if let Some(path) = dialog.file().and_then(|f| f.path()) {
                folder_entry.set_text(&format!("{}/", path.display()));
            }
        }

        dialog.hide();
    });

    browse.connect_clicked(move |_| chooser.show());

    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);

    controls.append(&destination);
    controls.append(&browse);
    controls.append(&download);
    controls.append(&cancel);

    let panel = gtk::Box::new(gtk::Orientation::Vertical, 14);
    panel.add_css_class("panel");
    panel.set_vexpand(true);

    let heading = gtk::Label::new(Some("TRANSFER STATUS"));
    heading.set_xalign(0.0);

    let status = gtk::Label::new(Some("Ready to download"));
    status.set_xalign(0.0);
    status.set_wrap(true);

    let progress = gtk::ProgressBar::new();
    progress.set_show_text(true);
    progress.set_text(Some("0%"));

    let details = gtk::Label::new(Some("Awaiting download"));
    details.add_css_class("muted");
    details.set_xalign(0.0);
    details.set_wrap(true);
    details.set_selectable(true);

    panel.append(&heading);
    panel.append(&status);
    panel.append(&progress);
    panel.append(&details);

    let footer = gtk::Label::new(Some(
        "v0.1.0-alpha.1  ·  Free software  ·  No ads or tracking",
    ));

    footer.add_css_class("muted");
    footer.set_xalign(0.0);

    let url_input = url.clone();
    let destination_input = destination.clone();

    download.connect_clicked(move |button| {
        let source = url_input.text().trim().to_owned();

        let target = match destination_path(&source, destination_input.text().trim()) {
            Ok(path) => path,
            Err(error) => {
                status.set_text(&error);
                return;
            }
        };

        cancel_token.store(false, Ordering::Relaxed);
        cancel.set_sensitive(true);
        button.set_sensitive(false);
        button.set_label("Downloading...");
        status.set_text("Connecting to server...");
        progress.set_fraction(0.0);
        progress.set_text(Some("Connecting"));
        details.set_text("");

        active.set(true);
        gear.queue_draw();

        let (tx, rx) = mpsc::channel();
        let thread_target = target.clone();
        let thread_cancel = cancel_token.clone();

        std::thread::spawn(move || {
            let result = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime
                    .block_on(download_controlled(
                        &source,
                        &thread_target,
                        thread_cancel,
                        |p| {
                            let _ = tx.send(Event::Progress(p));
                        },
                    ))
                    .map_err(|e| format!("{e:#}")),
                Err(e) => Err(e.to_string()),
            };

            let _ = tx.send(Event::Finished(result));
        });

        let button = button.clone();
        let cancel_button = cancel.clone();
        let status = status.clone();
        let progress = progress.clone();
        let details = details.clone();
        let gear = gear.clone();
        let angle = angle.clone();
        let active = active.clone();

        let mut unknown_length = true;

        glib::timeout_add_local(Duration::from_millis(40), move || {
            angle.set(angle.get() + std::f64::consts::TAU / 100.0);
            gear.queue_draw();

            loop {
                match rx.try_recv() {
                    Ok(Event::Progress(p)) => {
                        status.set_text("Downloading...");
                        unknown_length = p.total.is_none();

                        let speed = human_size(p.speed);

                        if let Some(total) = p.total {
                            let fraction = if total == 0 {
                                1.0
                            } else {
                                (p.downloaded as f64 / total as f64).clamp(0.0, 1.0)
                            };

                            progress.set_fraction(fraction);
                            progress.set_text(Some(&format!("{:.1}%", fraction * 100.0)));

                            let eta = if p.speed > 0.0 {
                                format!(
                                    "{:.0}s",
                                    total.saturating_sub(p.downloaded) as f64 / p.speed
                                )
                            } else {
                                "Calculating".into()
                            };

                            details.set_text(&format!(
                                "{} / {}   |   {}/s   |   ETA {}",
                                human_size(p.downloaded as f64),
                                human_size(total as f64),
                                speed,
                                eta
                            ));
                        } else {
                            progress.set_text(Some("Downloading"));
                            details.set_text(&format!(
                                "{} transferred   |   {}/s",
                                human_size(p.downloaded as f64),
                                speed
                            ));
                        }
                    }

                    Ok(Event::Finished(result)) => {
                        active.set(false);
                        gear.queue_draw();
                        cancel_button.set_sensitive(false);
                        button.set_sensitive(true);
                        button.set_label("Download");

                        match result {
                            Ok(report) => {
                                progress.set_fraction(1.0);
                                progress.set_text(Some("100%"));
                                status.set_text("Download complete!");

                                let warning = if report.partial_remaining {
                                    "\nWarning: .part cleanup required."
                                } else {
                                    ""
                                };

                                details.set_text(&format!(
                                    "Saved: {}\nSize: {}\nSHA-256: {}{}",
                                    target.display(),
                                    human_size(report.bytes as f64),
                                    report.sha256,
                                    warning
                                ));
                            }

                            Err(error) => {
                                progress.set_text(Some("Failed"));
                                if error == "Download cancelled" {
                                    status.set_text("Download cancelled");
                                } else {
                                    status.set_text("Download failed");
                                }
                                details.set_text(&error);
                            }
                        }

                        return glib::ControlFlow::Break;
                    }

                    Err(TryRecvError::Empty) => break,

                    Err(TryRecvError::Disconnected) => {
                        active.set(false);
                        gear.queue_draw();
                        cancel_button.set_sensitive(false);
                        button.set_sensitive(true);
                        button.set_label("Download");
                        status.set_text("Download worker stopped");
                        return glib::ControlFlow::Break;
                    }
                }
            }

            if unknown_length {
                progress.pulse();
            }

            glib::ControlFlow::Continue
        });
    });

    root.append(&header);
    root.append(&url);
    root.append(&controls);
    root.append(&panel);
    root.append(&footer);

    window.set_child(Some(&root));
    window.present();
}

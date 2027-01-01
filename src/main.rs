use download_manager::engine;

use anyhow::{Result, bail};
use std::path::Path;

#[tokio::main]
async fn main() -> Result<()> {
    println!("========================================");
    println!("  GHOSTKORE DOWNLOAD MANAGER");
    println!("  Version 0.1.0-alpha.1");
    println!("========================================");

    let args: Vec<String> = std::env::args().collect();

    if args.len() != 3 {
        println!("Usage:");
        println!("  gkdownload <URL> <output-file>");
        bail!("URL and output filename required");
    }

    engine::downloader::download(&args[1], Path::new(&args[2])).await
}

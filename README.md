# GhostKore Download Manager

Version: 0.1.0-alpha.1

A lightweight download manager from GhostKore Technologies.

Free software. No advertising. No forced accounts.
No tracking.

## Features

- HTTP and HTTPS downloads
- Streaming transfers
- Cancellation
- Automatic connection retries
- Safe resume on supported servers
- SHA-256 checksum calculation
- Existing-file overwrite protection
- Native GTK4 graphical interface
- Animated GhostKore mechanical gear

## Terminal Edition

Build:

    cargo build --locked --release --bin gkdownload

Usage:

    gkdownload <URL> <destination-file>

Press Ctrl+C to cancel a transfer.

## Desktop Edition

Build:

    cargo build --locked --release --features gui --bin gkdownload-gui

Launch:

    gkdownload-gui

GTK4 development libraries are required to build
the desktop edition.

## Platform

Initially developed and tested on Fedora Linux 44,
x86-64. Other distributions and operating systems
have not yet been verified.

## Resume and integrity

Interrupted downloads preserve partial files.
Safe resume requires a matching strong ETag and
server support for HTTP byte-range requests.

The downloader calculates SHA-256 checksums.
Compare them with trusted publisher checksums when available.

## Development status

Experimental alpha release. Download queues and
history are not yet implemented.

## License

GPL-3.0-or-later. See LICENSE.

## Website

https://ghostkore.com

Technology should serve humanity.

Why blend in when you were meant to stand out?

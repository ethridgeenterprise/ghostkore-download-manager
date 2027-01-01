#!/bin/sh
set -eu

cd "$(dirname "$0")"

if [ "$(uname -s)" != "Linux" ] ||
   [ "$(uname -m)" != "x86_64" ]; then
    echo "This release requires Linux x86-64."
    exit 1
fi

if [ -f gkdownload-gui ]; then
    if ldd ./gkdownload-gui | grep -q 'not found'; then
        echo "Missing runtime libraries."
        echo "On Fedora, install GTK4 and try again:"
        echo "sudo dnf install gtk4"
        exit 1
    fi

    install -Dm755 gkdownload-gui \
        "$HOME/.local/bin/gkdownload-gui"

    install -Dm644 ghostkore-download.svg \
        "$HOME/.local/share/icons/hicolor/scalable/apps/ghostkore-download.svg"

    mkdir -p "$HOME/.local/share/applications"

    cat > "$HOME/.local/share/applications/ghostkore-download.desktop" <<DESKTOP
[Desktop Entry]
Name=GhostKore Download Manager
Comment=Lightweight download manager
Exec="$HOME/.local/bin/gkdownload-gui"
Icon=$HOME/.local/share/icons/hicolor/scalable/apps/ghostkore-download.svg
Terminal=false
Type=Application
Categories=Network;FileTransfer;Utility;
StartupNotify=true
DESKTOP

    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$HOME/.local/share/applications"
    fi

    echo "GhostKore Desktop Edition installed."
else
    install -Dm755 gkdownload "$HOME/.local/bin/gkdownload"

    echo "GhostKore Terminal Edition installed."
    echo "Usage: $HOME/.local/bin/gkdownload URL filename"
fi

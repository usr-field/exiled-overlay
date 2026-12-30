#!/usr/bin/env bash
# Exiled Overlay: remove what install.sh added.
#
#   bash uninstall.sh
#
# Removes the program, the app-launcher entry and the icon. Your settings,
# history and key binds are kept (listed at the end), in case you come back.
set -euo pipefail

APP=exiled-overlay
PREFIX="${PREFIX:-$HOME/.local}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

BIN="$PREFIX/bin/$APP"
if [ -L "$BIN" ]; then
    printf 'Program: %s is a link (a developer setup); left as it is.\n' "$BIN"
elif [ -e "$BIN" ]; then
    rm -f "$BIN" && printf 'Removed %s\n' "$BIN"
fi

DESKTOP="$PREFIX/share/applications/$APP.desktop"
[ -e "$DESKTOP" ] && rm -f "$DESKTOP" && printf 'Removed %s\n' "$DESKTOP"
command -v update-desktop-database >/dev/null && update-desktop-database -q "$(dirname "$DESKTOP")" 2>/dev/null || true

# The note install.sh left about where to update from.
DATA="${XDG_DATA_HOME:-$HOME/.local/share}/$APP"
if [ -e "$DATA/install-folder" ]; then
    rm -f "$DATA/install-folder" && printf 'Removed %s\n' "$DATA/install-folder"
    rmdir "$DATA" 2>/dev/null || true
fi

for f in "$HERE"/assets/icons/hicolor/*/apps/*; do
    rel="${f#"$HERE"/assets/icons/hicolor/}"
    rm -f "$PREFIX/share/icons/hicolor/$rel"
done
printf 'Removed the icon from %s\n' "$PREFIX/share/icons/hicolor"

cat <<EOF

Kept (delete them yourself if you want everything gone):
  ~/.config/$APP/   settings, history, key binds, themes, trade account
  ~/.cache/$APP/    price data and item pictures
Your Niri config still includes the overlay's keys file; that line does
nothing without the program. To remove it, delete the line under
"// Exiled Overlay key binds" at the top of ~/.config/niri/config.kdl.
EOF

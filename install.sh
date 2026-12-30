#!/usr/bin/env bash
# Exiled Overlay: build and install for this user.
#
#   bash install.sh
#
# Puts the program in ~/.local/bin, and adds an app-launcher entry and
# its icon. Nothing outside your home folder; no sudo. Run it again after
# `git pull --ff-only` to update. Undo with: bash uninstall.sh
#
# PREFIX=/some/where bash install.sh   installs somewhere else instead.
set -euo pipefail

APP=exiled-overlay
PREFIX="${PREFIX:-$HOME/.local}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$HERE"

say()  { printf '%s\n' "$*"; }
warn() { printf '  ! %s\n' "$*"; }

say "Exiled Overlay: installing for $USER into $PREFIX"

# --- what it needs -------------------------------------------------------
missing=0
command -v cargo >/dev/null    || { warn "Rust (cargo) not found. Install it first (Arch: sudo pacman -S rust)."; missing=1; }
command -v wl-paste >/dev/null || { warn "wl-clipboard not found (Arch: sudo pacman -S wl-clipboard)."; missing=1; }
command -v cc >/dev/null       || { warn "Build tools (a C compiler and linker) not found (Arch: sudo pacman -S base-devel)."; missing=1; }
command -v niri >/dev/null || command -v plasmashell >/dev/null \
    || warn "Neither Niri nor KDE Plasma found. The overlay's price check works only on those two."
if command -v pkg-config >/dev/null; then
    pkg-config --exists gtk4 || { warn "GTK 4 not found (Arch: sudo pacman -S gtk4)."; missing=1; }
    pkg-config --exists gtk4-layer-shell-0 || pkg-config --exists gtk4-layer-shell \
        || { warn "gtk4-layer-shell not found (Arch: sudo pacman -S gtk4-layer-shell)."; missing=1; }
fi
[ "$missing" = 0 ] || { say "Install what's missing above, then run this again."; exit 1; }

# --- build ---------------------------------------------------------------
say "Building (the first build takes a few minutes)…"
# Quiet unless it fails: then build again with the full messages shown.
# --locked: exactly the library versions in Cargo.lock (the ones the
# project was tested with), never newer ones picked up on this machine.
cargo build --release --locked --quiet 2>/dev/null || cargo build --release --locked
BUILT="$HERE/target/release/$APP"

# --- the program -----------------------------------------------------------
BIN="$PREFIX/bin/$APP"
mkdir -p "$PREFIX/bin"
if [ -L "$BIN" ] && [ "$(readlink -f "$BIN")" = "$(readlink -f "$BUILT")" ]; then
    say "Program: $BIN already links to this build; left as it is."
else
    rm -f "$BIN"
    install -m 755 "$BUILT" "$BIN"
    say "Program: $BIN"
fi

# --- where to update from --------------------------------------------------
# The update notice (Settings → Updates) copies
# "cd <this folder> && git pull --ff-only && bash install.sh". The program
# learns the folder from this one-line file; no folder is built into it.
DATA="${XDG_DATA_HOME:-$HOME/.local/share}/$APP"
mkdir -p "$DATA"
printf '%s\n' "$HERE" > "$DATA/install-folder"
say "Updates from: $HERE"

# --- icon ----------------------------------------------------------------
ICONS="$PREFIX/share/icons/hicolor"
for f in assets/icons/hicolor/*/apps/*; do
    rel="${f#assets/icons/hicolor/}"
    install -D -m 644 "$f" "$ICONS/$rel"
done
say "Icon:    $ICONS"

# --- app-launcher entry ----------------------------------------------------
DESKTOP="$PREFIX/share/applications/$APP.desktop"
mkdir -p "$(dirname "$DESKTOP")"
cat > "$DESKTOP" <<EOF
[Desktop Entry]
Type=Application
Name=Exiled Overlay
GenericName=Price checker
Comment=Path of Exile 2 price checks on Niri and KDE Plasma
Exec="$BIN"
Icon=$APP
Terminal=false
Categories=Game;
Keywords=poe2;path of exile;price;trade;market;
StartupNotify=false
EOF
command -v update-desktop-database >/dev/null && update-desktop-database -q "$(dirname "$DESKTOP")" 2>/dev/null || true
say "Launcher entry: $DESKTOP"

# --- the copy key's permission (uinput) ----------------------------------
# The narrow rule: only whoever is logged in at the desktop gets the
# virtual keyboard (the same rule Steam's steam-devices package ships).
# Never the "input" group: it can read every keyboard on the computer.
if [ -w /dev/uinput ]; then
    say "Copy-key permission (/dev/uinput): OK"
else
    say ""
    warn "The overlay can't press the game's copy key yet: /dev/uinput isn't writable for you."
    say "    Add this rule once (it's the one Steam uses), then log out and back in:"
    say "      echo 'KERNEL==\"uinput\", SUBSYSTEM==\"misc\", TAG+=\"uaccess\", OPTIONS+=\"static_node=uinput\"' | sudo tee /etc/udev/rules.d/60-uinput-uaccess.rules"
    say "    Don't add yourself to the 'input' group for this: that lets every program read every key you type."
fi
if id -nG | tr ' ' '\n' | grep -qx input; then
    say ""
    say "Note: you're in the 'input' group. The overlay doesn't need it, and it lets every"
    say "program you run read every key you type. If you joined it only for this overlay,"
    say "the readme's \"uinput\" section shows the narrower rule and how to leave the group."
fi

# --- a running copy keeps the old version ------------------------------------
if pgrep -f "bin/$APP\$|release/$APP\$" >/dev/null 2>&1; then
    say ""
    say "The overlay is running: quit it (tray → Quit) and open it again to use this version."
fi

say ""
say "Done. Open \"Exiled Overlay\" from your app launcher."
say "The first time, a short guide sets up your league and keys."

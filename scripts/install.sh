#!/bin/sh
# Installs a release build for the current user. Wayland takes window icons from this entry.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
binary=${1:-$root/target/release/rustyshell}
data=${XDG_DATA_HOME:-$HOME/.local/share}

install -Dm755 "$binary" "$HOME/.local/bin/rustyshell"
install -Dm644 "$root/assets/icon.png" "$data/icons/hicolor/256x256/apps/rustyshell.png"
mkdir -p "$data/applications"
# The path is text for sed here, whatever characters the home folder's name has.
program=$(printf '%s' "$HOME/.local/bin/rustyshell" | sed 's/[\\&|]/\\&/g')
sed "s|^Exec=.*|Exec=$program|" "$root/assets/rustyshell.desktop" > "$data/applications/rustyshell.desktop"
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true

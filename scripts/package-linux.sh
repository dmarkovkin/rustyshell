#!/bin/sh
# Packs a release build into target/rustyshell-<version>-x86_64-linux.tar.gz.
# Usage: scripts/package-linux.sh [binary]  (default: target/release/rustyshell)
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
binary=${1:-$root/target/release/rustyshell}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
name=rustyshell-$version-x86_64-linux
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT

install -Dm755 "$binary" "$staging/$name/rustyshell"
install -Dm755 "$root/scripts/package-install.sh" "$staging/$name/install.sh"
install -Dm755 "$root/scripts/install.sh" "$staging/$name/scripts/install.sh"
install -Dm644 "$root/assets/icon.png" "$staging/$name/assets/icon.png"
install -Dm644 "$root/assets/rustyshell.desktop" "$staging/$name/assets/rustyshell.desktop"
install -Dm644 "$root/LICENSE" "$staging/$name/LICENSE"
install -Dm644 "$root/THIRD_PARTY_LICENSES.txt" "$staging/$name/THIRD_PARTY_LICENSES.txt"
install -Dm644 "$root/README.md" "$staging/$name/README.md"
tar --owner=root --group=root -czf "$root/target/$name.tar.gz" -C "$staging" "$name"
echo "$root/target/$name.tar.gz"

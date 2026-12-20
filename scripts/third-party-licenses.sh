#!/bin/sh
# Writes THIRD_PARTY_LICENSES.txt, the license texts of every crate in the
# Linux and Windows builds. Run after changing dependencies; needs cargo-about
# (cargo install cargo-about --locked --features cli).
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
cargo about generate --locked --fail -o THIRD_PARTY_LICENSES.txt about.hbs

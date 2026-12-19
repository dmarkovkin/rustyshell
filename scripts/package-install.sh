#!/bin/sh
# Installs rustyshell for the current user: ~/.local/bin, icon and menu entry.
# The top of the Linux package; scripts/package-linux.sh puts it there as install.sh.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
sh "$here/scripts/install.sh" "$here/rustyshell"
echo "Installed: $HOME/.local/bin/rustyshell"
command -v bwrap >/dev/null || echo "Note: bubblewrap is missing, sandboxes need it: install the bubblewrap package"
command -v git >/dev/null || echo "Note: git is missing: install the git package"

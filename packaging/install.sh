#!/bin/sh
set -eu
src_dir=$(CDPATH='' cd -- "$(dirname "$0")" && pwd)
dest=${1:-"$HOME/.local/opt/kith-server"}

if [ -L "$dest" ]; then
    echo "Refusing to overwrite symlink: $dest" >&2
    exit 1
fi
if [ -e "$dest" ]; then
    if [ ! -d "$dest" ] || [ ! -f "$dest/kithd" ]; then
        echo "Choose a different installation directory: $dest already exists and does not look like a Kith installation." >&2
        exit 1
    fi
fi

parent=$(dirname "$dest")
mkdir -p "$parent"
stage=$(mktemp -d "$parent/.kith-install.XXXXXX")
trap 'rm -rf "$stage"' EXIT

cp -R "$src_dir/." "$stage/"
chmod +x "$stage/kith" "$stage/kithd" "$stage/install.sh"
if [ -f "$stage/kith-desktop" ]; then
    chmod +x "$stage/kith-desktop"
fi

if [ -d "$dest" ]; then
    rm -rf "$dest"
fi
mv "$stage" "$dest"
trap - EXIT

printf 'Installed in %s\nCLI directory: %s\n' "$dest" "$dest"

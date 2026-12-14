#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ -d Kith.app ]; then
    dest=${1:-"$HOME/Applications/Kith.app"}
    source=Kith.app
    bin=$dest/Contents/MacOS
else
    edition=server
    if [ -f kith-desktop ]; then edition=desktop; fi
    dest=${1:-"$HOME/.local/opt/kith-$edition"}
    source=.
    bin=$dest
fi
if [ -e "$dest" ] || [ -L "$dest" ]; then
    echo "Choose a new installation directory: $dest already exists." >&2
    exit 1
fi
mkdir -p "$(dirname "$dest")"
cp -R "$source" "$dest"
printf 'Installed in %s\nCLI directory: %s\n' "$dest" "$bin"

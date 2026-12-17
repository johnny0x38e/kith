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
if [ -f "$stage/uninstall.sh" ]; then
    chmod +x "$stage/uninstall.sh"
fi
if [ -f "$stage/kith-desktop" ]; then
    chmod +x "$stage/kith-desktop"
fi

if [ -d "$dest" ]; then
    rm -rf "$dest"
fi
mv "$stage" "$dest"
trap - EXIT

bin_dir="$HOME/.local/bin"
mkdir -p "$bin_dir"
ln -sf "$dest/kith" "$bin_dir/kith"
ln -sf "$dest/kithd" "$bin_dir/kithd"

path_ready=0
case ":$PATH:" in
    *":$bin_dir:"*) path_ready=1 ;;
esac
if [ "$path_ready" -eq 0 ]; then
    for rc in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile"; do
        if [ -f "$rc" ] && ! grep -Fq "# Added by Kith install.sh" "$rc" 2>/dev/null; then
            printf '\nexport PATH="%s:$PATH"  # Added by Kith install.sh\n' "$bin_dir" >>"$rc" 2>/dev/null || true
        fi
    done
fi

printf 'Installed in %s\nCLI commands: %s/kith, %s/kithd\n' "$dest" "$bin_dir" "$bin_dir"
printf 'Uninstall: sh %s/uninstall.sh\n' "$dest"
if [ "$path_ready" -eq 0 ]; then
    printf 'Open a new shell, or run: export PATH="%s:$PATH"\n' "$bin_dir"
fi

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

service_was_running=0
stopped_standalone=0
if [ -d "$dest" ] && [ -x "$dest/kith" ]; then
    if "$dest/kith" service status >/dev/null 2>&1; then
        service_was_running=1
        "$dest/kith" service stop >/dev/null 2>&1 || true
    fi
    data_dir=$("$dest/kith" paths 2>/dev/null | sed -n 's/^data: //p' || true)
    if [ -n "$data_dir" ] && [ -f "$data_dir/run/kithd.pid" ]; then
        old_pid=$(tr -cd '0-9' <"$data_dir/run/kithd.pid" 2>/dev/null || true)
        if [ -n "$old_pid" ] && kill -0 "$old_pid" 2>/dev/null; then
            kill -TERM "$old_pid" 2>/dev/null || true
            i=0
            while [ "$i" -lt 15 ] && kill -0 "$old_pid" 2>/dev/null; do
                sleep 0.2 2>/dev/null || sleep 1
                i=$((i + 1))
            done
            if [ "$service_was_running" -eq 0 ]; then
                stopped_standalone=1
            fi
        fi
    fi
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
if [ "$service_was_running" -eq 1 ]; then
    if "$dest/kith" service start >/dev/null 2>&1; then
        printf 'Restarted the Kith user service.\n'
    else
        printf 'Could not restart the Kith user service automatically; run: kith service restart\n' >&2
    fi
elif [ "$stopped_standalone" -eq 1 ]; then
    printf 'Stopped the previous kithd process before replacing files. Start kithd when ready.\n'
fi
if [ "$path_ready" -eq 0 ]; then
    printf 'Open a new shell, or run: export PATH="%s:$PATH"\n' "$bin_dir"
fi

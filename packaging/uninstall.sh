#!/bin/sh
set -eu

usage() {
    cat <<'EOF'
Usage: sh uninstall.sh [--purge]

Stops and removes the Kith user service, then deletes this Server installation.
Both user and application data directories are kept unless --purge is passed.
EOF
}

purge=0
case "${1:-}" in
    --purge)
        purge=1
        ;;
    -h|--help)
        usage
        exit 0
        ;;
    "")
        ;;
    *)
        echo "error: unknown argument: $1" >&2
        usage >&2
        exit 2
        ;;
esac

dest=$(CDPATH='' cd -- "$(dirname "$0")" && pwd)
if [ "$dest" = "/" ] || [ "$dest" = "${HOME:-}" ] ||
    [ ! -f "$dest/kith" ] || [ ! -f "$dest/kithd" ]; then
    echo "Refusing to remove $dest: it does not look like a Kith Server installation." >&2
    exit 1
fi

if [ -x "$dest/kith" ] && "$dest/kith" --version >/dev/null 2>&1; then
    "$dest/kith" service uninstall >/dev/null 2>&1 || true
fi

if [ -n "${HOME:-}" ]; then
    for name in kith kithd; do
        link="$HOME/.local/bin/$name"
        if [ -L "$link" ]; then
            target=$(readlink "$link" 2>/dev/null || true)
            if [ "$target" = "$dest/$name" ]; then
                rm -f "$link"
            fi
        fi
    done
    for rc in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile"; do
        if [ -f "$rc" ] && grep -Fq "# Added by Kith install.sh" "$rc" 2>/dev/null; then
            tmp="$rc.kith-uninstall.$$"
            sed '/# Added by Kith install.sh/d' "$rc" >"$tmp" && mv "$tmp" "$rc"
        fi
    done
fi

if [ -x "$dest/kith" ]; then
    paths=$("$dest/kith" paths 2>/dev/null || true)
else
    paths=""
fi
user_dir=$(printf '%s\n' "$paths" | sed -n 's/^home: //p')
data_dir=$(printf '%s\n' "$paths" | sed -n 's/^data: //p')
case "${KITH_HOME:-}" in
    /*) ;;
    *) KITH_HOME="${HOME:-}/.kith" ;;
esac
if [ -z "$user_dir" ]; then
    user_dir="$KITH_HOME"
fi
if [ -z "$data_dir" ]; then
    if [ -n "${KITH_DATA_HOME:-}" ]; then
        data_dir="$KITH_DATA_HOME"
    elif [ "${KITH_HOME:-}" != "${HOME:-}/.kith" ]; then
        data_dir="$KITH_HOME/data"
    elif [ -n "${XDG_DATA_HOME:-}" ]; then
        data_dir="$XDG_DATA_HOME/kith"
    else
        data_dir="${HOME:-}/.local/share/kith"
    fi
fi

if [ "$purge" -eq 1 ]; then
    for dir in "$user_dir" "$data_dir"; do
        case "$dir" in
            /*) ;;
            *) echo "Refusing to purge an invalid directory" >&2; exit 1 ;;
        esac
        [ -d "$dir" ] || continue
        resolved=$(CDPATH='' cd -P -- "$dir" && pwd -P)
        if [ -L "$dir" ] || [ "$resolved" = / ] || [ "$resolved" = "${HOME:-}" ] ||
            { [ ! -f "$dir/credentials/token" ] && [ ! -f "$dir/database/kith.db" ] &&
              [ ! -f "$dir/state/desktop/window.json" ] && [ ! -f "$dir/state/desktop/servers.json" ]; }; then
            echo "Refusing to purge an unrecognized Kith directory: $dir" >&2
            exit 1
        fi
    done
fi

cd /
rm -rf "$dest"
printf 'Removed %s\n' "$dest"
if [ "$purge" -eq 1 ]; then
    for dir in "$data_dir" "$user_dir"; do
        if [ -d "$dir" ]; then
            rm -rf "$dir"
            printf 'Removed %s\n' "$dir"
        fi
    done
else
    printf 'Kept user directory %s and application data %s\n' "$user_dir" "$data_dir"
fi

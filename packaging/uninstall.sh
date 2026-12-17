#!/bin/sh
set -eu

usage() {
    cat <<'EOF'
Usage: sh uninstall.sh [--purge]

Stops and removes the Kith user service, then deletes this Server installation.
The data directory (default ~/.kith) is kept unless --purge is passed.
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

if [ -x "$dest/kith" ]; then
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

if [ -n "${KITH_HOME:-}" ]; then
    data_dir=$KITH_HOME
elif [ -n "${HOME:-}" ]; then
    data_dir=$HOME/.kith
else
    data_dir=
fi

cd /
rm -rf "$dest"
printf 'Removed %s\n' "$dest"

if [ "$purge" -eq 1 ]; then
    if [ -z "$data_dir" ] || [ "$data_dir" = "/" ] || [ "$data_dir" = "${HOME:-}" ]; then
        echo "Refusing to remove data directory: $data_dir" >&2
        exit 1
    fi
    if [ -d "$data_dir" ]; then
        rm -rf "$data_dir"
        printf 'Removed data directory %s\n' "$data_dir"
    else
        printf 'Data directory %s does not exist\n' "$data_dir"
    fi
else
    printf 'Data directory left in place: %s (pass --purge to remove it)\n' "$data_dir"
fi

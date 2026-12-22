#!/bin/sh
set -eu

usage() {
    cat <<'EOF'
Usage: install.sh [options] [DEST_DIR]

Options:
  -y, --yes     Non-interactive install (skip confirmation prompts)
      --start   Install and start the kithd user service after installing
      --no-start Do not start the kithd user service or prompt to start it
  -h, --help    Show this help message
EOF
}

src_dir=$(CDPATH='' cd -- "$(dirname "$0")" && pwd)
dest=""
yes=0
start_mode="auto"

while [ "$#" -gt 0 ]; do
    case "$1" in
        -y|--yes)
            yes=1
            shift
            ;;
        --start)
            if [ "$start_mode" = "no" ]; then
                printf 'Error: --start and --no-start cannot be used together.\n' >&2
                exit 2
            fi
            start_mode="start"
            shift
            ;;
        --no-start)
            if [ "$start_mode" = "start" ]; then
                printf 'Error: --start and --no-start cannot be used together.\n' >&2
                exit 2
            fi
            start_mode="no"
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        --)
            shift
            break
            ;;
        -*)
            printf 'Unknown option: %s\n' "$1" >&2
            usage >&2
            exit 2
            ;;
        *)
            if [ -n "$dest" ]; then
                printf 'Unexpected extra argument: %s\n' "$1" >&2
                exit 2
            fi
            dest="$1"
            shift
            ;;
    esac
done

if [ "$#" -gt 0 ]; then
    if [ -z "$dest" ]; then
        dest="$1"
        shift
    fi
    if [ "$#" -gt 0 ]; then
        printf 'Unexpected extra argument: %s\n' "$1" >&2
        exit 2
    fi
fi

if [ -z "$dest" ]; then
    dest="$HOME/.local/opt/kith-server"
fi

if [ -L "$dest" ]; then
    echo "Refusing to overwrite symlink: $dest" >&2
    exit 1
fi
first_install=1
if [ -e "$dest" ]; then
    if [ ! -d "$dest" ] || [ ! -f "$dest/kithd" ]; then
        echo "Choose a different installation directory: $dest already exists and does not look like a Kith installation." >&2
        exit 1
    fi
    first_install=0
fi

interactive=0
if [ "$yes" -eq 0 ] && [ -r /dev/tty ] && [ -w /dev/tty ]; then
    if (exec </dev/tty) 2>/dev/null; then
        interactive=1
    fi
fi

if [ "$interactive" -eq 1 ]; then
    if [ "$first_install" -eq 1 ]; then
        mode_label="new installation"
    else
        mode_label="upgrade"
    fi
    printf '\nWelcome to Kith Server installer (%s)\n' "$mode_label" >/dev/tty
    printf '  Source: %s\n' "$src_dir" >/dev/tty
    printf '  Target: %s\n\n' "$dest" >/dev/tty
    printf 'Proceed with installation? [y/N] ' >/dev/tty
    if ! IFS= read -r answer </dev/tty; then
        answer=""
    fi
    cr=$(printf '\r')
    answer=${answer%"$cr"}
    case "$answer" in
        y|Y|yes|YES|Yes) ;;
        *)
            printf 'Installation cancelled.\n' >/dev/tty
            exit 0
            ;;
    esac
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
elif [ "$start_mode" = "start" ]; then
    if "$dest/kith" service install --enable --now; then
        printf 'Installed and started the Kith user service.\n'
    else
        printf 'Could not install/start the Kith user service automatically; run: kith service install --enable --now\n' >&2
    fi
elif [ "$start_mode" = "no" ]; then
    printf 'To install and start the Kith user service later, run: kith service install --enable --now\n'
elif [ "$stopped_standalone" -eq 1 ]; then
    printf 'Stopped the previous kithd process before replacing files. Start kithd when ready (or run: kith service install --enable --now).\n'
elif [ "$first_install" -eq 1 ]; then
    if [ "$interactive" -eq 1 ]; then
        printf '\nInstall and start the Kith background service now? [Y/n] ' >/dev/tty
        if ! IFS= read -r start_answer </dev/tty; then
            start_answer="n"
        fi
        cr=$(printf '\r')
        start_answer=${start_answer%"$cr"}
        case "$start_answer" in
            ""|y|Y|yes|YES|Yes)
                if "$dest/kith" service install --enable --now; then
                    printf 'Installed and started the Kith user service.\n'
                else
                    printf 'Could not install/start the Kith user service automatically; run: kith service install --enable --now\n' >&2
                fi
                ;;
            *)
                printf 'Start it later with: kith service install --enable --now\n'
                ;;
        esac
    else
        printf 'To install and start the Kith user service, run: kith service install --enable --now\n'
    fi
fi

if [ "$path_ready" -eq 0 ]; then
    printf 'Open a new shell, or run: export PATH="%s:$PATH"\n' "$bin_dir"
fi

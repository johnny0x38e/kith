#!/bin/bash
set -euo pipefail
umask 077

mode=${1:---preview}

die() { echo "$*" >&2; exit 1; }
[[ $# -le 2 && ( $mode == --preview || $mode == --apply ) ]] || die "Usage: bash $0 [--preview|--apply] [database]"
command -v sqlite3 >/dev/null || die "sqlite3 with FTS5 and trigram support is required"
dev="$(cd "$(dirname "$0")" && pwd)"
init="$dev/../../crates/kith-store/migrations/0001_init.sql"

if [[ -n ${2:-} ]]; then
    db=$2
else
    if [[ ${KITH_DATA_HOME:-} =~ [^[:space:]] ]]; then
        data=$KITH_DATA_HOME
    elif [[ ${KITH_HOME:-} =~ [^[:space:]] ]]; then
        data=$KITH_HOME/data
    else
        case "$(uname -s)" in
            Darwin) data="$HOME/Library/Application Support/Kith" ;;
            Linux)
                data="$HOME/.local/share/kith"
                if [[ ${XDG_DATA_HOME:-} == /* ]]; then data="$XDG_DATA_HOME/kith"; fi
                ;;
            *) die "On Windows use migrate-db.ps1" ;;
        esac
    fi
    [[ $data == /* ]] || data=$PWD/$data
    db="$data/database/kith.db"
fi
echo "Database: $db"
[[ $db == /* && -f $db ]] || die "Expected an existing absolute database path: $db"
cd "$(dirname "$db")"
if [[ $mode == --apply ]]; then
    command -v lsof >/dev/null || die "lsof is required"
    if lsof -t "$db" >/dev/null 2>&1; then
        die "Database in use. Quit Kith and stop kithd first."
    fi
fi

backup=$(mktemp -d kith-backup.XXXXXXXX)
cd "$backup"
sqlite3 -batch -bail -readonly "$db" '.backup original.db'
[[ -s original.db ]] || die "Missing or empty backup: $PWD/original.db"
echo "Backup: $PWD/original.db"
# A fresh WAL snapshot has no sidecars. Let SQLite initialize them on the copy only.
snapshot() {
    sqlite3 -batch -bail "$PWD/original.db" "$@"
}
check=$(snapshot 'PRAGMA integrity_check;') || die "Could not run integrity_check on $PWD/original.db"
[[ $check == ok ]] || die "Backup integrity check failed: $check"
cp -R "$dev/migrations" .
sqlite3 -batch -bail expected.db < "$init"
migrate() {
    sqlite3 -batch -bail "$1" < migrations/run.sql
}

snapshot '.backup preview.db'
echo "Preview:"
migrate "$PWD/preview.db"
if [[ $mode == --apply ]]; then
    if lsof -t "$db" >/dev/null 2>&1; then die "Database reopened. Stop kithd first."; fi
    echo "Applying to $db"
    migrate "$db"
    echo "Migration complete."
else
    echo "Original database unchanged. Preview: $PWD/preview.db"
fi

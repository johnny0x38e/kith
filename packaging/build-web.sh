#!/usr/bin/env bash
# Build the release browser resources shared by local builds and the installers.
set -euo pipefail

root=$(CDPATH='' cd -- "$(dirname "$0")/.." && pwd)
cd "$root"

die() {
    echo "error: $*" >&2
    exit 1
}

case "${1:-}" in
    ''|--locked) ;;
    *) die "usage: bash packaging/build-web.sh [--locked]" ;;
esac
(( $# <= 1 )) || die "usage: bash packaging/build-web.sh [--locked]"

bindgen=${WASM_BINDGEN:-wasm-bindgen}
expected_bindgen=$(awk -F'"' '/^name = "wasm-bindgen"$/ { found = 1; next } found && /^version = / { print $2; exit }' Cargo.lock)
[[ -n $expected_bindgen ]] || die "could not read the wasm-bindgen version from Cargo.lock"
command -v "$bindgen" >/dev/null 2>&1 ||
    die "wasm-bindgen not found; install with: cargo install wasm-bindgen-cli --version $expected_bindgen --locked"
actual_bindgen=$("$bindgen" --version | awk '{ print $2 }')
[[ $actual_bindgen == "$expected_bindgen" ]] ||
    die "wasm-bindgen-cli $expected_bindgen required (found $actual_bindgen)"
command -v wasm-opt >/dev/null 2>&1 ||
    die "wasm-opt not found; install Binaryen (see docs/web.md)"

www=crates/kith-web/www
pkg=$www/pkg
tmp_base=${TMPDIR:-/tmp}
stage=$(mktemp -d "${tmp_base%/}/kith-web-build.XXXXXX")

remove_dir() {
    local target=$1 attempt
    for attempt in 1 2 3 4 5; do
        if rm -rf "$target" 2>/dev/null; then
            return 0
        fi
        sleep 0.5
    done
    return 1
}

cleanup() {
    if [[ -e $stage ]] && ! remove_dir "$stage"; then
        echo "warning: could not remove temporary directory $stage" >&2
    fi
    return 0
}
trap cleanup EXIT
mkdir "$stage/pkg"

cargo build --release "$@" -p kith-web --target wasm32-unknown-unknown
"$bindgen" --target web --out-dir "$stage/pkg" target/wasm32-unknown-unknown/release/kith_web.wasm

file_bytes() {
    wc -c < "$1" | tr -d '[:space:]'
}

wasm=$stage/pkg/kith_web_bg.wasm
optimized=$stage/optimized.wasm
[[ -s $wasm ]] || die "wasm-bindgen did not produce $wasm"
before=$(file_bytes "$wasm")
wasm-opt --version
wasm-opt "$wasm" -Oz -o "$optimized"
[[ -s $optimized ]] || die "wasm-opt did not produce an optimized module"
after=$(file_bytes "$optimized")
if (( after < before )); then
    mv "$optimized" "$wasm"
else
    printf 'wasm-opt output (%s bytes) did not reduce the original size; keeping the original\n' "$after"
fi
final=$(file_bytes "$wasm")
awk -v before="$before" -v after="$final" 'BEGIN { printf "WASM: %d -> %d bytes (%.2f%% smaller)\n", before, after, 100 * (before-after) / before }'

cargo run --release "$@" -p kith-core --example precompress -- "$stage/pkg"
for suffix in br gz; do
    if [[ -f $wasm.$suffix ]]; then
        printf 'WASM.%s: %s bytes\n' "$suffix" "$(file_bytes "$wasm.$suffix")"
    fi
done

mkdir -p "$www/assets"
cp assets/icons/flying.svg assets/icons/perched.svg "$www/assets/"
# Publish the whole generated directory only after optimization and compression succeed.
if [[ -e $pkg ]]; then
    remove_dir "$pkg" || die "could not remove existing $pkg"
fi
mkdir -p "$pkg"
cp -R "$stage/pkg"/. "$pkg"/

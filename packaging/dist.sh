#!/usr/bin/env bash
# Local equivalent of the Prerelease workflow's web, native, and package jobs.
# Builds Web assets and native binaries for one platform, then calls packaging/package.sh.
# Run on the matching host OS: macOS for macos-*, x86_64 Linux for linux-x86_64,
# Git Bash on Windows for windows-x86_64.
set -euo pipefail

root=$(CDPATH='' cd -- "$(dirname "$0")/.." && pwd)
cd "$root"

die() {
    echo "error: $*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Usage: bash packaging/dist.sh [platform]

Platforms:
  macos-arm64      macOS Apple Silicon
  macos-x86_64     macOS Intel (cross-compiles from Apple Silicon if the target is installed)
  linux-x86_64     Linux x86_64
  windows-x86_64   Windows x86_64 (run in Git Bash)

Omit platform to use the host platform.
EOF
}

case "${1:-}" in
    -h|--help)
        usage
        exit 0
        ;;
esac

host_kernel=$(uname -s)
host_arch=$(uname -m)

detect_host_platform() {
    case "$host_kernel" in
        Darwin)
            case "$host_arch" in
                arm64|aarch64) printf '%s\n' macos-arm64 ;;
                x86_64|amd64) printf '%s\n' macos-x86_64 ;;
                *) die "unsupported macOS architecture: $host_arch" ;;
            esac
            ;;
        Linux)
            case "$host_arch" in
                x86_64|amd64) printf '%s\n' linux-x86_64 ;;
                *) die "unsupported Linux architecture: $host_arch" ;;
            esac
            ;;
        MINGW*|MSYS*|CYGWIN*) printf '%s\n' windows-x86_64 ;;
        *) die "unsupported host platform: $host_kernel $host_arch" ;;
    esac
}

platform=${1:-$(detect_host_platform)}
case "$platform" in
    macos-arm64|macos-x86_64|linux-x86_64|windows-x86_64) ;;
    *)
        usage >&2
        die "unknown platform '$platform'"
        ;;
esac

case "$platform" in
    macos-*)
        [[ $host_kernel == Darwin ]] || die "cannot build $platform on $host_kernel; run this on macOS"
        ;;
    linux-x86_64)
        [[ $host_kernel == Linux && ( $host_arch == x86_64 || $host_arch == amd64 ) ]] ||
            die "cannot build $platform on $host_kernel $host_arch; run this on x86_64 Linux"
        ;;
    windows-x86_64)
        [[ $host_kernel == MINGW* || $host_kernel == MSYS* || $host_kernel == CYGWIN* ]] ||
            die "cannot build $platform on $host_kernel $host_arch; run this in Git Bash on Windows"
        ;;
esac

require_cmd() {
    command -v "$1" >/dev/null 2>&1 || die "required command not found: $1"
}

require_cmd cargo
case "$platform" in
    macos-*)
        for tool in codesign ditto hdiutil iconutil plutil sips; do
            require_cmd "$tool"
        done
        ;;
    linux-x86_64)
        if ! command -v nfpm >/dev/null 2>&1; then
            die "nfpm not found; install nfpm 2.43.0 from https://github.com/goreleaser/nfpm/releases (see .github/workflows/prerelease.yaml for the pinned URL and checksum)"
        fi
        ;;
    windows-x86_64)
        if ! command -v 7z >/dev/null 2>&1; then
            for seven_zip_dir in "/c/Program Files/7-Zip" "/c/Program Files (x86)/7-Zip"; do
                if [[ -x "$seven_zip_dir/7z.exe" ]]; then
                    PATH="$seven_zip_dir:$PATH"
                    export PATH
                    break
                fi
            done
        fi
        for tool in cygpath 7z; do
            require_cmd "$tool"
        done
        ;;
esac

expected_bindgen=$(awk -F'"' '/^name = "wasm-bindgen"$/ { found = 1; next } found && /^version = / { print $2; exit }' Cargo.lock)
if ! command -v wasm-bindgen >/dev/null 2>&1; then
    die "wasm-bindgen not found; install with: cargo install wasm-bindgen-cli --version ${expected_bindgen:-0.2.130} --locked"
fi
actual_bindgen=$(wasm-bindgen --version 2>/dev/null | awk '{ print $2 }')
if [[ -n $expected_bindgen && $actual_bindgen != "$expected_bindgen" ]]; then
    die "wasm-bindgen-cli $expected_bindgen required (found ${actual_bindgen:-unknown}); install with: cargo install wasm-bindgen-cli --version $expected_bindgen --locked"
fi

version=$(awk -F'"' '/^version = / { print $2; exit }' Cargo.toml)
[[ -n $version ]] || die "could not read workspace version from Cargo.toml"

export CARGO_INCREMENTAL=0
export CARGO_PROFILE_RELEASE_STRIP=debuginfo
export CARGO_PROFILE_RELEASE_OPT_LEVEL=2

echo "==> Building Web assets"
mkdir -p crates/kith-web/www/assets
cp assets/icons/flying.svg assets/icons/perched.svg crates/kith-web/www/assets/
cargo build --release --locked -p kith-web --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir crates/kith-web/www/pkg target/wasm32-unknown-unknown/release/kith_web.wasm
cargo run --release --locked -p kith-core --example precompress -- crates/kith-web/www/pkg

target_dir=target/release
target_triple=
if [[ $platform == macos-* ]]; then
    requested_arch=${platform#macos-}
    host_arch_norm=$host_arch
    if [[ $host_arch_norm == aarch64 ]]; then
        host_arch_norm=arm64
    fi
    if [[ $host_arch_norm != "$requested_arch" ]]; then
        if [[ $requested_arch == arm64 ]]; then
            target_triple=aarch64-apple-darwin
        else
            target_triple=x86_64-apple-darwin
        fi
        if command -v rustup >/dev/null 2>&1; then
            installed_targets=$(rustup target list --installed 2>/dev/null || true)
            if ! grep -qx "$target_triple" <<<"$installed_targets"; then
                die "Rust target $target_triple is not installed; run: rustup target add $target_triple"
            fi
        fi
        target_dir="target/$target_triple/release"
    fi
fi

build_log=$(mktemp)
trap 'rm -f "$build_log"' EXIT

echo "==> Building native binaries ($platform)"
if [[ -n $target_triple ]]; then
    cargo build --locked --release --target "$target_triple" \
        -p kith -p kithd -p kith-desktop --features kith-desktop/gpui \
        --message-format=json-render-diagnostics >"$build_log"
else
    cargo build --locked --release \
        -p kith -p kithd -p kith-desktop --features kith-desktop/gpui \
        --message-format=json-render-diagnostics >"$build_log"
fi

find_out_dir() {
    local marker=$1 line dir
    line=$(grep -F '"reason":"build-script-executed"' "$build_log" | grep -F "$marker" | tail -n 1 || true)
    [[ -n $line ]] || die "could not find build script output for $marker"
    dir=$(printf '%s\n' "$line" | sed -n 's/.*"out_dir":"\([^"]*\)".*/\1/p' | sed 's/\\\\/\//g')
    [[ -n $dir ]] || die "could not parse out_dir for $marker"
    printf '%s\n' "$dir"
}

if [[ $platform == macos-* ]]; then
    icon_dir=$(find_out_dir '/kith-ui#')
    cp "$icon_dir/flying-macos.png" "$target_dir/"
elif [[ $platform == windows-* ]]; then
    icon_dir=$(find_out_dir '/kith-desktop#')
    cp "$icon_dir/flying.ico" "$target_dir/"
fi

echo "==> Packaging $platform $version"
bash packaging/package.sh "$platform" "$version" "$target_dir"

echo "==> Writing checksums"
if command -v sha256sum >/dev/null 2>&1; then
    (cd "$root/dist" && sha256sum Kith-* >SHA256SUMS)
else
    (cd "$root/dist" && shasum -a 256 Kith-* >SHA256SUMS)
fi
cp "$root/packaging/VERIFY.md" "$root/dist/VERIFY.md"

echo "==> Packages written to $root/dist"
ls -1 "$root/dist"/Kith-*"$version"* 2>/dev/null || true
echo "Checksums: $root/dist/SHA256SUMS"
echo "Verification guide: $root/dist/VERIFY.md"

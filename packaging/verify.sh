#!/usr/bin/env bash
# Verify the Kith packages listed in dist/SHA256SUMS.
set -euo pipefail

root=$(CDPATH='' cd -- "$(dirname "$0")/.." && pwd)
cd "$root"
dist=${1:-dist}

if [[ ! -f "$dist/SHA256SUMS" ]]; then
    echo "error: missing $dist/SHA256SUMS; run \`just dist\` first or pass the directory containing SHA256SUMS" >&2
    exit 1
fi

cd "$dist"
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum -c SHA256SUMS --ignore-missing
else
    shasum -a 256 -c SHA256SUMS --ignore-missing
fi

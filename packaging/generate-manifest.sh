#!/usr/bin/env bash
# Generate release-manifest.json from $DIST_DIR/SHA256SUMS and sign it with Ed25519.
set -euo pipefail

dist_dir=${DIST_DIR:-dist}
tag=${TAG:?TAG is required (e.g. v0.1.0-alpha.17)}
repo=${REPO:-johnny0x38e/kith}
version=${tag#v}
if [[ -n ${CHANNEL:-} ]]; then
    channel=$CHANNEL
elif [[ $version == *-* ]]; then
    channel=prerelease
else
    channel=stable
fi
case $channel in
    stable|prerelease) ;;
    *)
        echo "Invalid CHANNEL: $channel (expected stable or prerelease)" >&2
        exit 1
        ;;
esac

breaking_schema=${BREAKING_SCHEMA:-false}
case $breaking_schema in
    true|false) ;;
    *)
        echo "Invalid BREAKING_SCHEMA: $breaking_schema (expected true or false)" >&2
        exit 1
        ;;
esac

published_at=${PUBLISHED_AT:-$(date -u +%Y-%m-%dT%H:%M:%SZ)}
public_key_file=${PUBLIC_KEY_FILE:-packaging/update-public-key.b64}
notes_file=${NOTES_FILE:-}
sums_file="$dist_dir/SHA256SUMS"
manifest_file="$dist_dir/release-manifest.json"
sig_file="$dist_dir/release-manifest.json.sig"

if [[ ! -f $sums_file ]]; then
    echo "SHA256SUMS not found: $sums_file" >&2
    exit 1
fi
command -v jq >/dev/null 2>&1 || {
    echo "jq is required to generate release-manifest.json" >&2
    exit 1
}

notes=""
if [[ -n $notes_file ]]; then
    if [[ ! -f $notes_file ]]; then
        echo "NOTES_FILE not found: $notes_file" >&2
        exit 1
    fi
    notes=$(cat "$notes_file")
fi

file_size() {
    local path=$1
    if stat -c %s "$path" >/dev/null 2>&1; then
        stat -c %s "$path"
    else
        stat -f %z "$path"
    fi
}

assets_json='[]'
while IFS= read -r line || [[ -n $line ]]; do
    line=${line%$'\r'}
    [[ -z $line ]] && continue
    sha=$(printf '%s\n' "$line" | awk '{print $1}')
    name=$(printf '%s\n' "$line" | awk '{print $2}')
    name=${name#\*}
    [[ -z $sha || -z $name ]] && continue

    if [[ ! $sha =~ ^[0-9a-fA-F]{64}$ ]]; then
        echo "Invalid SHA-256 entry in $sums_file for $name" >&2
        exit 1
    fi
    sha=$(printf '%s' "$sha" | tr '[:upper:]' '[:lower:]')

    if [[ ! $name =~ ^Kith-(Desktop|Server)-(.+)-(macos-arm64|macos-x86_64|linux-x86_64|windows-x86_64)(-setup)?\.(dmg|deb|rpm|exe|zip|tar\.gz)$ ]]; then
        echo "Skipping unrecognized artifact: $name" >&2
        continue
    fi
    raw_kind=${BASH_REMATCH[1]}
    asset_version=${BASH_REMATCH[2]}
    platform=${BASH_REMATCH[3]}
    format=${BASH_REMATCH[5]}
    if [[ $asset_version != "$version" ]]; then
        echo "Artifact version mismatch for $name (expected $version, found $asset_version)" >&2
        exit 1
    fi
    kind=$(printf '%s' "$raw_kind" | tr '[:upper:]' '[:lower:]')

    path="$dist_dir/$name"
    if [[ ! -f $path ]]; then
        echo "Artifact listed in SHA256SUMS is missing: $path" >&2
        exit 1
    fi
    size=$(file_size "$path")
    url="https://github.com/$repo/releases/download/$tag/$name"

    assets_json=$(jq -c \
        --arg kind "$kind" \
        --arg platform "$platform" \
        --arg format "$format" \
        --arg name "$name" \
        --arg url "$url" \
        --arg sha256 "$sha" \
        --argjson size "$size" \
        '. + [{kind: $kind, platform: $platform, format: $format, name: $name, url: $url, sha256: $sha256, size: $size}]' \
        <<<"$assets_json")
done <"$sums_file"

asset_count=$(jq 'length' <<<"$assets_json")
if (( asset_count == 0 )); then
    echo "No matching release assets found in $sums_file" >&2
    exit 1
fi

jq -n \
    --arg version "$version" \
    --arg tag "$tag" \
    --arg channel "$channel" \
    --arg published_at "$published_at" \
    --arg release_url "https://github.com/$repo/releases/tag/$tag" \
    --arg notes "$notes" \
    --argjson breaking_schema "$breaking_schema" \
    --argjson assets "$assets_json" \
    '{
        schema_version: 1,
        version: $version,
        tag: $tag,
        channel: $channel,
        published_at: $published_at,
        release_url: $release_url,
        notes: $notes,
        breaking_schema: $breaking_schema,
        assets: $assets
    }' >"$manifest_file"

echo "Generated $manifest_file ($asset_count assets)"

expected_pubkey=""
if [[ -f $public_key_file ]]; then
    expected_pubkey=$(grep -vE '^[[:space:]]*(#|$)' "$public_key_file" | head -n 1 | tr -d '[:space:]' || true)
fi

signing_key_pem=${SIGNING_KEY_PEM:-}
signing_key_file=${SIGNING_KEY_FILE:-}
tmp_key=""
tmp_der=""
cleanup() {
    if [[ -n $tmp_key ]]; then rm -f "$tmp_key"; fi
    if [[ -n $tmp_der ]]; then rm -f "$tmp_der"; fi
}
trap cleanup EXIT

key_path=""
if [[ -n $signing_key_file ]]; then
    if [[ ! -f $signing_key_file ]]; then
        echo "SIGNING_KEY_FILE not found: $signing_key_file" >&2
        exit 1
    fi
    key_path=$signing_key_file
elif [[ -n $signing_key_pem ]]; then
    tmp_key=$(mktemp)
    chmod 600 "$tmp_key"
    printf '%s\n' "$signing_key_pem" >"$tmp_key"
    key_path=$tmp_key
fi

if [[ -n $expected_pubkey && -z $key_path ]]; then
    echo "Refusing to leave release-manifest.json unsigned because $public_key_file configures a public key." >&2
    exit 1
fi

if [[ -z $key_path ]]; then
    echo "Notice: no signing key configured; skipping $sig_file" >&2
    rm -f "$sig_file"
    exit 0
fi

command -v openssl >/dev/null 2>&1 || {
    echo "openssl is required to sign release-manifest.json" >&2
    exit 1
}

if [[ -n $expected_pubkey ]]; then
    tmp_der=$(mktemp)
    openssl pkey -in "$key_path" -pubout -outform DER -out "$tmp_der"
    der_len=$(file_size "$tmp_der")
    if (( der_len != 44 )); then
        echo "Unexpected Ed25519 public key DER length: $der_len (expected 44)" >&2
        exit 1
    fi
    derived_pubkey=$(tail -c 32 "$tmp_der" | base64 | tr -d '[:space:]')
    if [[ $derived_pubkey != "$expected_pubkey" ]]; then
        echo "Signing key does not match public key in $public_key_file" >&2
        exit 1
    fi
fi

sig_b64=$(openssl pkeyutl -sign -inkey "$key_path" -rawin -in "$manifest_file" | base64 | tr -d '[:space:]')
printf '%s\n' "$sig_b64" >"$sig_file"
echo "Signed $manifest_file -> $sig_file"

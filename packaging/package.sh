#!/usr/bin/env bash
set -euo pipefail

platform=${1:?platform required}
version=${2:?version required}
native=${3:-target/release}
www=${4:-crates/kith-web/www}
dest=$PWD/dist
mkdir -p "$dest"
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
ext=
if [[ $platform == windows-* ]]; then ext=.exe; fi

smoke() (
    set -euo pipefail
    local bin=$1 port=$2
    local url=http://127.0.0.1:$port
    local home=$temp/home-$port
    "$bin/kith$ext" --version | tr -d '\r' | grep -Fx "kith $version"
    "$bin/kithd$ext" --home "$home" --listen "127.0.0.1:$port" &
    local pid=$!
    trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true' EXIT
    curl --retry 6 --retry-connrefused --retry-delay 1 --max-time 20 -fsS "$url/healthz"
    kill -0 "$pid"
    "$bin/kith$ext" --url "$url" --home "$home" project list
    curl -fsS "$url/v1/version" | grep -F "\"version\":\"$version\""
    for file in index.html pkg/kith_web.js pkg/kith_web_bg.wasm; do
        local route=$file
        if [[ $file == index.html ]]; then route=; fi
        curl -fsS "$url/$route" -o "$temp/response"
        cmp "$temp/response" "$www/$file"
    done
)

for edition in Server Desktop; do
    name=Kith-$edition-$version-$platform
    root=$temp/$name
    bin=$root
    resources=$root
    if [[ $platform == macos-* && $edition == Desktop ]]; then
        bin=$root/Kith.app/Contents/MacOS
        resources=$root/Kith.app/Contents/Resources
    fi
    mkdir -p "$bin" "$resources/web"
    cp LICENSE NOTICE "$resources/"
    cp "$www/index.html" "$resources/web/"
    cp -R "$www/pkg" "$resources/web/"
    cp "$native/kith$ext" "$native/kithd$ext" "$bin/"
    if [[ $edition == Desktop ]]; then cp "$native/kith-desktop$ext" "$bin/"; fi
    if [[ -n $ext ]]; then
        cp packaging/install.ps1 "$root/"
    else
        cp packaging/install.sh "$root/"
        chmod +x "$root/install.sh" "$bin"/kith*
    fi
    if [[ $bin != "$root" ]]; then
        sed -e "s/@VERSION@/${version%%-*}/" -e "s/@BUILD@/${GITHUB_RUN_NUMBER:-1}/" packaging/Info.plist > "$root/Kith.app/Contents/Info.plist"
        plutil -lint "$root/Kith.app/Contents/Info.plist"
        codesign --force --sign - "$bin/kith" "$bin/kithd"
        codesign --force --sign - "$root/Kith.app"
        codesign --verify --deep --strict "$root/Kith.app"
    fi
    case $platform in
        windows-*) (cd "$temp" && 7z a -tzip "$dest/$name.zip" "$name" >/dev/null) ;;
        macos-*) ditto -c -k --keepParent "$root" "$dest/$name.zip" ;;
        linux-*) tar -czf "$dest/$name.tar.gz" -C "$temp" "$name" ;;
        *) exit 1 ;;
    esac
    if [[ $edition == Desktop ]]; then smoke "$bin" 17435; else smoke "$bin" 17434; fi
done

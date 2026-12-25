#!/usr/bin/env bash
# Build Kith Desktop/Server packages from prebuilt binaries and Web assets.
# Each package's smoke() runs the staged kith/kithd from a temporary KITH_HOME on
# localhost port 19495, checks health, version, CLI auth and Web assets,
# then kills the process and removes the temporary directory. It does not install
# or modify a system service or the user's real ~/.kith.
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

copy_web() {
    local web_dest=$1
    mkdir -p "$web_dest/assets"
    cp "$www/index.html" "$www/manifest.webmanifest" "$www/sw.js" "$web_dest/"
    cp assets/icons/flying.svg assets/icons/perched.svg "$web_dest/assets/"
    cp "$www"/assets/*.png "$web_dest/assets/"
    cp -R "$www/pkg" "$web_dest/"
    # Synced source trees may carry 0600/0700 modes; root-owned packages must keep Web assets readable.
    chmod -R a+rX "$web_dest"
}

smoke() (
    set -euo pipefail
    local bin=$1 port=$2
    local url=http://127.0.0.1:$port
    local home=$temp/home-$port
    local -x KITH_DATA_HOME="$home/data"
    "$bin/kith$ext" --version | tr -d '\r' | grep -Fx "kith $version"
    "$bin/kithd$ext" --version | tr -d '\r' | grep -Fx "kithd $version"
    "$bin/kithd$ext" --home "$home" --listen "127.0.0.1:$port" &
    local pid=$!
    trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true' EXIT

    local deadline=$((SECONDS + 20))
    local ready=0
    while (( SECONDS < deadline )); do
        if curl -fsS --max-time 1 "$url/healthz" >/dev/null 2>&1; then
            ready=1
            break
        fi
        if ! kill -0 "$pid" 2>/dev/null; then
            echo "kithd exited before becoming ready at $url" >&2
            exit 1
        fi
        sleep 0.1
    done
    if (( ready != 1 )); then
        echo "timed out waiting for kithd at $url" >&2
        exit 1
    fi
    curl -fsS "$url/healthz"
    kill -0 "$pid"
    "$bin/kith$ext" --url "$url" --home "$home" project list
    curl -fsS "$url/v1/version" | grep -F "\"version\":\"$version\""
    for file in index.html assets/flying.svg assets/perched.svg pkg/kith_web.js pkg/kith_web_bg.wasm; do
        local route=$file
        if [[ $file == index.html ]]; then route=; fi
        curl -fsS "$url/$route" -o "$temp/response"
        if [[ $file == assets/* ]]; then
            cmp "$temp/response" "assets/icons/${file#assets/}"
        else
            cmp "$temp/response" "$www/$file"
        fi
    done
)

package_server() {
    local name=Kith-Server-$version-$platform
    local root=$temp/$name
    mkdir -p "$root"
    cp LICENSE NOTICE "$root/"
    copy_web "$root/web"
    cp "$native/kith$ext" "$native/kithd$ext" "$root/"
    if [[ -n $ext ]]; then
        cp packaging/install.ps1 packaging/uninstall.ps1 "$root/"
    else
        cp packaging/install.sh packaging/uninstall.sh "$root/"
        chmod +x "$root/install.sh" "$root/uninstall.sh" "$root/kith" "$root/kithd"
    fi
    echo "==> Smoke test $name (temporary kithd on 127.0.0.1:19495)"
    smoke "$root" 19495
    case $platform in
        windows-*) (cd "$temp" && 7z a -tzip "$dest/$name.zip" "$name" >/dev/null) ;;
        macos-*) ditto -c -k --keepParent "$root" "$dest/$name.zip" ;;
        linux-*) tar -czf "$dest/$name.tar.gz" -C "$temp" "$name" ;;
        *) exit 1 ;;
    esac
}

package_desktop_macos() {
    local name=Kith-Desktop-$version-$platform
    local app=$temp/macos-desktop/Kith.app
    local bin=$app/Contents/MacOS
    local resources=$app/Contents/Resources
    mkdir -p "$bin" "$resources"
    cp LICENSE NOTICE "$resources/"
    copy_web "$resources/web"
    cp "$native/kith" "$native/kithd" "$native/kith-desktop" "$bin/"
    chmod +x "$bin/kith" "$bin/kithd" "$bin/kith-desktop"

    local iconset=$temp/Kith.iconset
    mkdir -p "$iconset"
    for size in 16 32 128 256 512; do
        for scale in 1 2; do
            local suffix=""
            if [[ $scale == 2 ]]; then suffix="@2x"; fi
            local pixels=$((size * scale))
            sips -z "$pixels" "$pixels" "$native/flying-macos.png" \
                --out "$iconset/icon_${size}x${size}${suffix}.png" >/dev/null
        done
    done
    iconutil -c icns "$iconset" -o "$resources/Kith.icns"
    sed -e "s/@VERSION@/${version%%-*}/" -e "s/@BUILD@/${GITHUB_RUN_NUMBER:-1}/" \
        packaging/macos/Info.plist >"$app/Contents/Info.plist"
    plutil -lint "$app/Contents/Info.plist"
    codesign --force --sign - "$bin/kith" "$bin/kithd"
    codesign --force --sign - "$app"
    codesign --verify --deep --strict "$app"

    echo "==> Smoke test $name (temporary kithd on 127.0.0.1:19495)"
    smoke "$bin" 19495

    local dmg_root=$temp/dmg
    mkdir -p "$dmg_root"
    cp -R "$app" "$dmg_root/Kith.app"
    ln -s /Applications "$dmg_root/Applications"
    local dmg=$temp/$name.dmg
    if diskutil image create from --help >/dev/null 2>&1; then
        diskutil image create from --volumeName "Kith" --format UDZO "$dmg_root" "$dmg" >/dev/null
    else
        hdiutil create -volname "Kith" -srcfolder "$dmg_root" -format UDZO "$dmg" >/dev/null
    fi
    hdiutil verify "$dmg" >/dev/null
    mv -f "$dmg" "$dest/$name.dmg"
}

package_desktop_windows() {
    local name=Kith-Desktop-$version-$platform
    local root=$temp/$name
    mkdir -p "$root"
    cp LICENSE NOTICE "$root/"
    copy_web "$root/web"
    cp "$native/kith.exe" "$native/kithd.exe" "$native/kith-desktop.exe" "$root/"

    echo "==> Smoke test $name (temporary kithd on 127.0.0.1:19495)"
    smoke "$root" 19495

    local iscc=""
    if command -v iscc >/dev/null 2>&1; then
        iscc=$(command -v iscc)
    elif command -v ISCC.exe >/dev/null 2>&1; then
        iscc=$(command -v ISCC.exe)
    elif [[ -x "/c/Program Files/Inno Setup 7/ISCC.exe" ]]; then
        iscc="/c/Program Files/Inno Setup 7/ISCC.exe"
    elif [[ -x "/c/Program Files (x86)/Inno Setup 7/ISCC.exe" ]]; then
        iscc="/c/Program Files (x86)/Inno Setup 7/ISCC.exe"
    elif [[ -x "/c/Program Files (x86)/Inno Setup 6/ISCC.exe" ]]; then
        iscc="/c/Program Files (x86)/Inno Setup 6/ISCC.exe"
    elif [[ -x "/c/Program Files/Inno Setup 6/ISCC.exe" ]]; then
        iscc="/c/Program Files/Inno Setup 6/ISCC.exe"
    else
        echo "Inno Setup compiler (ISCC.exe) not found" >&2
        exit 1
    fi

    local win_src win_dest win_iss
    win_src=$(cygpath -wa "$root")
    win_dest=$(cygpath -wa "$dest")
    win_iss=$(cygpath -wa "packaging/windows/kith.iss")
    local iscc_args=(
        "/DAppVersion=$version"
        "/DNumericVersion=${version%%-*}.0"
        "/DSourceDir=$win_src"
        "/DOutputDir=$win_dest"
        "/DOutputBaseFilename=$name-setup"
    )
    if [[ -f $native/flying.ico ]]; then
        local win_ico
        win_ico=$(cygpath -wa "$native/flying.ico")
        iscc_args+=("/DSetupIconFile=$win_ico")
    fi
    MSYS_NO_PATHCONV=1 "$iscc" /Q "${iscc_args[@]}" "$win_iss"
    test -s "$dest/$name-setup.exe"
}

package_desktop_linux() {
    local name=Kith-Desktop-$version-$platform
    local stage=$temp/linux-desktop
    mkdir -p "$stage/bin"
    cp "$native/kith" "$native/kithd" "$native/kith-desktop" "$stage/bin/"
    chmod +x "$stage/bin/kith" "$stage/bin/kithd" "$stage/bin/kith-desktop"
    copy_web "$stage/share/kith/web"

    echo "==> Smoke test $name (temporary kithd on 127.0.0.1:19495)"
    smoke "$stage/bin" 19495

    # Match the X11 icon's 8 px inset on a 128 px canvas without changing the Web asset.
    sed 's/viewBox="0 0 350 350"/viewBox="-25 -25 400 400"/' assets/icons/flying.svg >"$stage/kith.svg"
    grep -q 'viewBox="-25 -25 400 400"' "$stage/kith.svg" || {
        echo "Unexpected application icon viewBox in assets/icons/flying.svg" >&2
        exit 1
    }

    sed \
        -e "s|@VERSION@|$version|g" \
        -e "s|@STAGE@|$stage|g" \
        -e "s|@ROOT@|$PWD|g" \
        packaging/linux/nfpm.yaml >"$temp/nfpm.yaml"
    nfpm package --config "$temp/nfpm.yaml" --packager deb --target "$dest/$name.deb"
    nfpm package --config "$temp/nfpm.yaml" --packager rpm --target "$dest/$name.rpm"

    local expected_paths=(
        "/usr/bin/kith"
        "/usr/bin/kithd"
        "/usr/bin/kith-desktop"
        "/usr/share/kith/web/index.html"
        "/usr/share/kith/web/manifest.webmanifest"
        "/usr/share/kith/web/sw.js"
        "/usr/share/applications/kith.desktop"
        "/usr/share/icons/hicolor/scalable/apps/kith.svg"
    )
    if command -v dpkg-deb >/dev/null 2>&1; then
        local deb_list
        deb_list=$(dpkg-deb -c "$dest/$name.deb")
        for path in "${expected_paths[@]}"; do
            grep -Eq "( |\./|/)${path#/}$" <<<"$deb_list"
        done
    fi
    if command -v rpm >/dev/null 2>&1; then
        local rpm_list
        rpm_list=$(rpm -qlp "$dest/$name.rpm")
        for path in "${expected_paths[@]}"; do
            grep -Fx "$path" <<<"$rpm_list" >/dev/null
        done
    fi
    test -s "$dest/$name.deb"
    test -s "$dest/$name.rpm"
}

package_server
case $platform in
    macos-*) package_desktop_macos ;;
    windows-*) package_desktop_windows ;;
    linux-*) package_desktop_linux ;;
    *) exit 1 ;;
esac

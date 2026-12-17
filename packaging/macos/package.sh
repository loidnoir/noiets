#!/bin/bash
set -euo pipefail
export LC_ALL=C
unset CDPATH

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

[[ $# == 4 ]] || fail "Usage: $0 <arm64-binary> <x86_64-binary> <unpacked-sparkle-directory> <empty-output-directory>"
[[ $(uname -s) == Darwin ]] || fail 'Packaging requires macOS and Xcode with Icon Composer support (26 or later).'

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
repo=$(cd -- "$script_dir/../.." && pwd -P)
arm64=$1
x86_64=$2
[[ $arm64 == /* ]] || arm64="$PWD/$arm64"
[[ $x86_64 == /* ]] || x86_64="$PWD/$x86_64"
sparkle=$(cd -- "$3" && pwd -P) || fail "Expected an unpacked Sparkle directory: $3"
output=$(cd -- "$4" && pwd -P) || fail "Expected an existing empty output directory: $4"

require_empty_output() {
    local entry
    entry=$(find "$output" -mindepth 1 -maxdepth 1 -print -quit)
    [[ -z $entry ]] || fail "Expected an empty output directory: $output"
}
require_empty_output

version=$(awk '
    /^[[:space:]]*\[/ { package = ($0 ~ /^[[:space:]]*\[package\][[:space:]]*(#.*)?$/) }
    package && /^[[:space:]]*version[[:space:]]*=[[:space:]]*"/ {
        split($0, fields, "\"")
        print fields[2]
        exit
    }
' "$repo/Cargo.toml")
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail 'Expected a numeric [package] version (major.minor.patch) in Cargo.toml.'
minimum=$(plutil -extract LSMinimumSystemVersion raw -o - "$script_dir/Info.plist")

check_executable() {
    local arch=$1 path=$2 required
    if [[ ! -f $path || $(xcrun lipo -archs "$path") != "$arch" ]] ||
        ! xcrun otool -hv "$path" | awk '$1 ~ /^MH_MAGIC/ && $5 == "EXECUTE" { found = 1 } END { exit !found }'; then
        fail "Expected a thin $arch executable: $path"
    fi
    required=$(xcrun vtool -show-build "$path" | awk '
        $1 == "cmd" { mac = ($2 == "LC_VERSION_MIN_MACOSX") }
        $1 == "platform" { mac = ($2 == "MACOS") }
        mac && ($1 == "minos" || $1 == "version") && !seen++ { print $2 }
    ')
    [[ $required =~ ^[0-9]+\.[0-9]+(\.[0-9]+)?$ ]] || fail "Expected a macOS deployment target in $path"
    awk -v required="$required" -v minimum="$minimum" 'BEGIN {
        split(required, built, ".")
        split(minimum, bundle, ".")
        for (i = 1; i <= 3; i++) {
            if (built[i] + 0 != bundle[i] + 0) exit (built[i] + 0 > bundle[i] + 0)
        }
    }' || fail "$path requires macOS $required; rebuild with MACOSX_DEPLOYMENT_TARGET=$minimum."
}
check_executable arm64 "$arm64"
check_executable x86_64 "$x86_64"

check_universal() {
    case $(xcrun lipo -archs "$1") in
        'arm64 x86_64'|'x86_64 arm64') ;;
        *) fail "Expected arm64 and x86_64 slices in $1" ;;
    esac
}

source_framework="$sparkle/Sparkle.framework"
[[ -s $sparkle/LICENSE && -L $source_framework/Versions/Current ]] || fail 'Expected the official Sparkle framework and LICENSE in the unpacked directory.'
[[ $(plutil -extract CFBundleShortVersionString raw -o - "$source_framework/Resources/Info.plist") == 2.11.0 ]] || fail 'Expected Sparkle 2.11.0.'

tmp=$(mktemp -d "${TMPDIR:-/tmp}/noiets-package.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
stage="$tmp/stage"
app="$stage/Noiets.app"
contents="$app/Contents"
resources="$contents/Resources"
plist="$contents/Info.plist"
executable="$contents/MacOS/Noiets"
framework="$contents/Frameworks/Sparkle.framework"
mkdir -p "$contents/MacOS" "$contents/Frameworks" "$resources"

xcrun lipo -create "$arm64" "$x86_64" -output "$executable"
chmod 755 "$executable"
check_universal "$executable"
ditto --norsrc --noextattr --noqtn "$source_framework" "$framework"
for code in Sparkle Autoupdate Updater.app/Contents/MacOS/Updater \
    XPCServices/Downloader.xpc/Contents/MacOS/Downloader XPCServices/Installer.xpc/Contents/MacOS/Installer; do
    check_universal "$framework/Versions/Current/$code"
done
cp "$sparkle/LICENSE" "$resources/Sparkle-LICENSE.txt"
cp "$repo/assets/fonts/Libron-OFL.txt" "$resources/Libron-OFL.txt"

icon_plist="$tmp/icon.plist"
xcrun --sdk macosx actool --platform macosx --target-device mac --minimum-deployment-target "$minimum" \
    --app-icon AppIcon --output-partial-info-plist "$icon_plist" --compile "$resources" "$script_dir/AppIcon.icon" >&2
[[ -s $resources/AppIcon.icns && -s $resources/Assets.car ]] || fail 'actool did not generate both the legacy and Icon Composer app icons.'
cp "$script_dir/Info.plist" "$plist"
plutil -insert CFBundleShortVersionString -string "$version" "$plist"
plutil -insert CFBundleVersion -string "$version" "$plist"
for key in CFBundleIconFile CFBundleIconName; do
    icon_value=$(plutil -extract "$key" raw -expect string -o - "$icon_plist")
    plutil -insert "$key" -string "$icon_value" "$plist"
done
plutil -lint -s "$plist"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --deep --strict --all-architectures --verbose=2 "$app"

ln -s /Applications "$stage/Applications"
image="Noiets-$version.dmg"
hdiutil create -quiet -volname Noiets -srcfolder "$stage" -fs HFS+ -format UDZO "$tmp/$image"
require_empty_output
mv -n "$tmp/$image" "$output/$image"
[[ ! -e $tmp/$image ]] || fail "Could not publish the DMG without overwriting $output/$image."
printf '%s\n' "$output/$image"

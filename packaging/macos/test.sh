#!/bin/bash
set -euo pipefail
export LC_ALL=C
unset CDPATH

if [[ $# != 1 ]]; then
    printf 'Usage: %s <unpacked-sparkle-directory>\n' "$0" >&2
    exit 1
fi

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
repo=$(cd -- "$script_dir/../.." && pwd -P)
sparkle=$(cd -- "$1" && pwd -P)
version=$(awk -F '"' '/^version = "/ {print $2; exit}' "$repo/Cargo.toml")
tmp=$(mktemp -d "${TMPDIR:-/tmp}/noiets-test.XXXXXXXX")
mount="$tmp/mount"
cleanup() {
    if [[ -n ${mounted:-} ]]; then
        hdiutil detach "$mount" -quiet || return
    fi
    rm -rf -- "$tmp"
}
trap cleanup EXIT

output="$tmp/output directory"
mkdir "$output" "$mount"
printf 'int main(void) { return 0; }\n' > "$tmp/main.c"
for arch in arm64 x86_64; do
    xcrun --sdk macosx clang -arch "$arch" -mmacosx-version-min=14.0 \
        "$tmp/main.c" -o "$tmp/$arch"
done

cd "$tmp"
bash "$script_dir/package.sh" arm64 x86_64 "$sparkle" "$output"
[[ $(ls -A "$output") == "Noiets-$version.dmg" ]]
image="$output/Noiets-$version.dmg"
hdiutil verify "$image" -quiet
hdiutil attach "$image" -readonly -nobrowse -mountpoint "$mount" -quiet
mounted=1
[[ $(ls -A "$mount") == $'Applications\nNoiets.app' ]]
[[ $(readlink "$mount/Applications") == /Applications ]]

app="$mount/Noiets.app"
plist="$app/Contents/Info.plist"
resources="$app/Contents/Resources"
expect_key() {
    [[ $(plutil -extract "$1" raw -o - "$plist") == "$2" ]]
}
expect_key CFBundleExecutable Noiets
expect_key CFBundleIdentifier com.noiets.Noiets
expect_key CFBundlePackageType APPL
expect_key CFBundleShortVersionString "$version"
expect_key CFBundleVersion "$version"
expect_key LSMinimumSystemVersion 14.0
expect_key CFBundleIconName AppIcon
expect_key CFBundleIconFile AppIcon
expect_key SUFeedURL https://github.com/loidnoir/noiets/releases/latest/download/appcast.xml
expect_key SUPublicEDKey s4IvLrN8q7QPy2yRDcx+D3B0bz1u1mXOiONI6Cl6xZo=
expect_key SUEnableAutomaticChecks true
[[ -s "$resources/AppIcon.icns" && -s "$resources/Assets.car" ]]
cmp "$sparkle/LICENSE" "$resources/Sparkle-LICENSE.txt"
cmp "$repo/assets/fonts/Libron-OFL.txt" "$resources/Libron-OFL.txt"
[[ -x "$app/Contents/MacOS/Noiets" ]]
expect_universal() {
    xcrun lipo "$1" -verify_arch arm64
    xcrun lipo "$1" -verify_arch x86_64
}
expect_universal "$app/Contents/MacOS/Noiets"
framework="$app/Contents/Frameworks/Sparkle.framework"
[[ -L "$framework/Versions/Current" ]]
[[ $(plutil -extract CFBundleShortVersionString raw -o - "$framework/Resources/Info.plist") == 2.11.0 ]]
for executable in Sparkle Autoupdate Updater.app/Contents/MacOS/Updater \
    XPCServices/Downloader.xpc/Contents/MacOS/Downloader XPCServices/Installer.xpc/Contents/MacOS/Installer; do
    expect_universal "$framework/Versions/Current/$executable"
done
codesign --verify --deep --strict --all-architectures "$app"

expect_failure() {
    local diagnostic=$1
    shift
    if bash "$script_dir/package.sh" "$@" > "$tmp/failure.log" 2>&1; then
        printf 'Expected packaging to fail: %s\n' "$diagnostic" >&2
        exit 1
    fi
    grep -F "$diagnostic" "$tmp/failure.log"
}
expect_failure 'empty output directory' arm64 x86_64 "$sparkle" "$output"
mkdir "$tmp/empty"
expect_failure 'Expected a thin arm64 executable' x86_64 arm64 "$sparkle" "$tmp/empty"
xcrun --sdk macosx clang -arch arm64 -mmacosx-version-min=15.0 "$tmp/main.c" -o "$tmp/newer"
expect_failure 'requires macOS 15.0' newer x86_64 "$sparkle" "$tmp/empty"
[[ -z $(ls -A "$tmp/empty") ]]
printf 'Fixture DMG and packaging checks passed.\n'

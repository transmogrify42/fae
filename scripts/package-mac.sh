#!/bin/bash
# Builds Fae.app for Apple silicon and Intel, and puts it into a disk image. Run it from the
# repository, on a Mac with what the documentation lists for building:
#
#   scripts/package-mac.sh dist
#
# Other people's Macs refuse an app that Apple doesn't know. With a certificate and a profile
# from `xcrun notarytool store-credentials`, it is signed and sent to Apple:
#
#   scripts/package-mac.sh dist "Developer ID Application: NAME (TEAM)" PROFILE
set -euo pipefail
mkdir -p "${1:?where to put it}"
out=$(realpath "$1")
identity=${2:--}
profile=${3:-}
cd "$(dirname "$0")/.."

export MACOSX_DEPLOYMENT_TARGET=14.2
target=${CARGO_TARGET_DIR:-target}
programs=()
for computer in aarch64 x86_64; do
    rustup target add "$computer-apple-darwin"
    cargo build --release --locked -p fae-cli --target "$computer-apple-darwin"
    programs+=("$target/$computer-apple-darwin/release/fae")
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app=$work/Fae/Fae.app/Contents
mkdir -p "$app/MacOS" "$app/Resources"
lipo -create "${programs[@]}" -output "$app/MacOS/fae"
strip "$app/MacOS/fae"

version=$(cargo pkgid -p fae-cli | sed 's/.*[#@]//')
cp crates/fae-cli/src/Info.plist "$app/"
for name in CFBundleShortVersionString CFBundleVersion; do
    /usr/libexec/PlistBuddy -c "Add :$name string $version" "$app/Info.plist"
done

icons=$work/fae.iconset
mkdir "$icons"
# Small icons have a simpler drawing.
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        pixels=$((scale * size))
        drawing=fae
        [ $pixels -gt 32 ] || drawing=fae-small
        name=icon_${size}x$size
        [ $scale = 1 ] || name=$name@2x
        sips -z $pixels $pixels packaging/$drawing.png --out "$icons/$name.png" >/dev/null
    done
done
iconutil --convert icns "$icons" --output "$app/Resources/fae.icns"
cargo about generate --locked --fail -m crates/fae-cli/Cargo.toml packaging/licenses.hbs \
    -o "$app/Resources/licenses.txt"

time=--timestamp
[ "$identity" != - ] || time=--timestamp=none
codesign --force --options runtime $time --sign "$identity" \
    --entitlements packaging/mac/entitlements.plist "$work/Fae/Fae.app"

ln -s /Applications "$work/Fae/Applications"
rm -f "$out/Fae.dmg"
hdiutil create -volname Fae -srcfolder "$work/Fae" -format ULFO "$out/Fae.dmg"
if [ -n "$profile" ]; then
    codesign --timestamp --sign "$identity" "$out/Fae.dmg"
    xcrun notarytool submit "$out/Fae.dmg" --keychain-profile "$profile" --wait
    xcrun stapler staple "$out/Fae.dmg"
fi
ls -l "$out/Fae.dmg"

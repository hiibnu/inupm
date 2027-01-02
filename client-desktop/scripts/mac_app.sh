#!/bin/bash
# Makes target/inupm.app: macOS shows notifications for nothing but an app of its
# own. Without a word it is a debug build for this Mac, which uses the same data as
# `cargo run`. With `--release` it is the one to give to others.
#
#   scripts/mac_app.sh && open target/inupm.app
#
# macOS says of an app from the internet that it may be malware unless Apple has
# checked it. `--release` has it checked if the Keychain holds a "Developer ID
# Application" certificate and, under the name `inupm`, a sign-in for notarytool:
# see "Without a warning on macOS" in backend/docs/INSTALL.md. Without the
# certificate the signature names nobody, and only the Mac that built the app opens
# it without a word.
set -euo pipefail
cd "$(dirname "$0")/.."

case ${1:-} in
  '') profile=debug id=inupm.local ;;
  --release) profile=release id=inupm.desktop ;;
  *) echo "usage: scripts/mac_app.sh [--release]" >&2 && exit 2 ;;
esac

# Nothing or one word on purpose.
cargo build --locked ${1:-}
version=$(cargo pkgid -p inupm)
contents=target/inupm.app/Contents
rm -rf target/inupm.app
mkdir -p "$contents/MacOS" "$contents/Resources"
cp "target/$profile/inupm" "$contents/MacOS/"
cp crates/app/icon/icon.icns "$contents/Resources/"
cp crates/app/Info.plist "$contents/"
plutil -insert CFBundleIdentifier -string "$id" "$contents/Info.plist"
plutil -insert CFBundleExecutable -string inupm "$contents/Info.plist"
plutil -insert CFBundleIconFile -string icon "$contents/Info.plist"
plutil -insert CFBundlePackageType -string APPL "$contents/Info.plist"
plutil -insert CFBundleShortVersionString -string "${version##*[#@]}" "$contents/Info.plist"
plutil -insert CFBundleVersion -string "${INUPM_BUILD:-0}" "$contents/Info.plist"
plutil -insert NSHighResolutionCapable -bool true "$contents/Info.plist"

certificate='Developer ID Application'
if [[ $profile == debug ]] ||
  ! security find-identity -v -p codesigning | grep "$certificate" >/dev/null; then
  codesign --force --sign - target/inupm.app
  exit
fi
# Apple only checks what has the hardened runtime, which takes microphone and camera
# away from an app that does not name them.
codesign --force --options runtime --timestamp --entitlements crates/app/inupm.entitlements \
  --sign "$certificate" target/inupm.app
ditto -c -k --keepParent target/inupm.app target/inupm.zip
xcrun notarytool submit target/inupm.zip --keychain-profile inupm --wait
rm target/inupm.zip
# With the answer of Apple inside, the app also opens without a connection.
xcrun stapler staple target/inupm.app
spctl --assess --type execute --verbose target/inupm.app

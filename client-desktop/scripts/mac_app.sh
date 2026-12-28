#!/bin/bash
# Makes target/inupm.app: macOS shows notifications for nothing but an app of its
# own. Without a word it is a debug build for this Mac, which uses the same data as
# `cargo run`. With `--release` it is the one to give to others.
#
#   scripts/mac_app.sh && open target/inupm.app
#
# The signature names nobody, so macOS warns on every other Mac.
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
mkdir -p "$contents/MacOS"
cp "target/$profile/inupm" "$contents/MacOS/"
cp crates/app/Info.plist "$contents/"
plutil -insert CFBundleIdentifier -string "$id" "$contents/Info.plist"
plutil -insert CFBundleExecutable -string inupm "$contents/Info.plist"
plutil -insert CFBundlePackageType -string APPL "$contents/Info.plist"
plutil -insert CFBundleShortVersionString -string "${version##*[#@]}" "$contents/Info.plist"
plutil -insert NSHighResolutionCapable -bool true "$contents/Info.plist"
codesign --force --sign - target/inupm.app

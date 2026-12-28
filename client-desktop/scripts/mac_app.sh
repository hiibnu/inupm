#!/bin/bash
# Makes target/inupm.app from a debug build, for this Mac only: macOS shows
# notifications for nothing but an app of its own. It uses the same data as
# `cargo run`. The signature means nothing on another computer.
#
#   scripts/mac_app.sh && open target/inupm.app
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --locked
contents=target/inupm.app/Contents
rm -rf target/inupm.app
mkdir -p "$contents/MacOS"
cp target/debug/inupm "$contents/MacOS/"
cp crates/app/Info.plist "$contents/"
plutil -insert CFBundleIdentifier -string inupm.local "$contents/Info.plist"
plutil -insert CFBundleExecutable -string inupm "$contents/Info.plist"
plutil -insert CFBundlePackageType -string APPL "$contents/Info.plist"
plutil -insert NSHighResolutionCapable -bool true "$contents/Info.plist"
codesign --force --sign - target/inupm.app

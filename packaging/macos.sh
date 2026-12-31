#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=14.2
target_dir="${CARGO_TARGET_DIR:-target}"
cargo build --release --locked --target aarch64-apple-darwin --target x86_64-apple-darwin
app="$target_dir/Dacton Voice (GigaAM v3).app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create "$target_dir/aarch64-apple-darwin/release/dacton-voice-gigaam" "$target_dir/x86_64-apple-darwin/release/dacton-voice-gigaam" -output "$app/Contents/MacOS/dacton-voice-gigaam"
cp packaging/Info.plist "$app/Contents/"
cp assets/dacton-voice.icns LICENSE THIRD-PARTY.txt "$app/Contents/Resources/"
codesign --force --deep --sign - "$app"
codesign --verify --strict "$app"
echo "$app"

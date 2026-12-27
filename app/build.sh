#!/bin/sh
# Build the Mac app in the project folder. Its name comes from app/Info.plist. Needs Rust and Apple's command line tools.
set -e
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=15.0
[ -f jcz150.cor ] || { echo "Copy ComMarker's jcz150.cor into this folder first."; exit 1; }
# The Terminal program too, so both always drive the laser the same way.
cargo build --release
# SwiftPM does not notice a new engine library, so make it link again.
rm -f app/.build/release/LightBeamStudio
(cd app && swift build -c release)
NAME=$(plutil -extract CFBundleName raw app/Info.plist)
APP="$NAME.app"
NEW="target/app/$APP"
rm -rf "$NEW"
mkdir -p "$NEW/Contents/MacOS" "$NEW/Contents/Resources"
cp app/.build/release/LightBeamStudio "$NEW/Contents/MacOS/$NAME"
cp app/Info.plist "$NEW/Contents/"
cp -R app/Resources/* jcz150.cor "$NEW/Contents/Resources/"
codesign --force --sign - "$NEW"
rm -rf "$APP"
mv "$NEW" "$APP"
echo "Built $APP"

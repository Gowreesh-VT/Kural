#!/bin/sh
# Builds Kural.app. Usage: apps/mac/build.sh [debug|release]
# Set KURAL_IDENTITY to a signing identity's name, so macOS remembers permissions between builds.
set -eu
kind=${1:-release}
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
export MACOSX_DEPLOYMENT_TARGET=15.0

# The engine and its bindings.
"$root/engine/kural-swift/make-bindings.sh" "$PWD/Generated/new"
mkdir -p Generated/swift Generated/ffi
put() { cmp -s "$1" "$2" || cp "$1" "$2"; }
put Generated/new/kural_engine.swift Generated/swift/kural_engine.swift
put Generated/new/kural_engineFFI.h Generated/ffi/kural_engineFFI.h
put Generated/new/module.modulemap Generated/ffi/module.modulemap
put Generated/new/libkural_swift.a Generated/libkural_swift.a
rm -r Generated/new
[ "${2:-}" = engine-only ] && exit

(cd "$root/engine" && cargo build --release -p kural-worker)
swift build -c release --package-path Worker
swift build -c "$kind"

app="$PWD/.build/Kural.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/helpers"
cp App/Info.plist "$app/Contents/Info.plist"
cp "$(swift build -c "$kind" --show-bin-path)/Kural" "$app/Contents/MacOS/Kural"
cp -R Fonts "$app/Contents/Resources/Fonts"
xcrun actool Assets.xcassets --compile "$app/Contents/Resources" --platform macosx --minimum-deployment-target 15.0 \
  --app-icon AppIcon --accent-color AccentColor --output-partial-info-plist "$PWD/.build/assets.plist" > /dev/null
helpers="$app/Contents/Resources/helpers"
worker=$(swift build -c release --package-path Worker --show-bin-path)
cp "$worker/kural-worker" "$helpers/kural-speech"
cp -R "$worker"/Worker_BodhanMetal.bundle "$helpers/"
cp "$root/engine/target/release/kural-worker" "$helpers/kural-voices"

identity=${KURAL_IDENTITY:--}
for file in "$helpers/kural-speech" "$helpers/kural-voices"; do
  codesign --force --options runtime --sign "$identity" "$file"
done
codesign --force --options runtime --entitlements App/Kural.entitlements --sign "$identity" "$app"
codesign --verify --strict "$app"
echo "$app"

#!/bin/sh
# Builds the engine for the Mac app and writes its Swift bindings.
# Usage: engine/kural-swift/make-bindings.sh <output folder>
set -eu
out=$1
cd "$(dirname "$0")/.."
cargo build --release -p kural-swift
library=target/release/libkural_swift.a
mkdir -p "$out"
for kind in --swift-sources --headers; do
  target/release/make-bindings "$kind" "$library" "$out"
done
target/release/make-bindings --modulemap --module-name kural_engineFFI \
  --modulemap-filename module.modulemap "$library" "$out"
cp "$library" "$out"

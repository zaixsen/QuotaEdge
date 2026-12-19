#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export MACOSX_DEPLOYMENT_TARGET=13.0
app="dist/Quota Edge.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp Info.plist "$app/Contents/"
cp ../LICENSE ../THIRD-PARTY-NOTICES.txt "$app/Contents/Resources/"
for arch in arm64 x86_64; do
  target="$arch-apple-darwin"
  if [ "$arch" = arm64 ]; then target=aarch64-apple-darwin; fi
  cargo build --locked --release --target "$target"
  xcrun swiftc -swift-version 5 -O -target "$arch-apple-macos13.0" \
    -import-objc-header Bridge.h QuotaEdge.swift \
    "target/$target/release/libquota_edge_mac.a" \
    -framework AppKit -framework ServiceManagement -framework Security \
    -o "dist/edge-$arch"
done
bin="$app/Contents/MacOS/QuotaEdge"
lipo -create dist/edge-arm64 dist/edge-x86_64 -output "$bin"
lipo "$bin" -verify_arch arm64 x86_64
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict --verbose "$app"
ditto -c -k --keepParent "$app" dist/QuotaEdge-macOS-Universal.zip
cd dist
shasum -a 256 QuotaEdge-macOS-Universal.zip > SHA256SUMS.txt

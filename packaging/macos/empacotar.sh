#!/bin/bash
# Monta target/macos/DogTerm.app (Intel + Apple Silicon) e DogTerm.dmg. Roda só no macOS.
set -euo pipefail
cd "$(dirname "$0")/../.."
export MACOSX_DEPLOYMENT_TARGET=11.0

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=target/macos
app=$out/dmg/DogTerm.app
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$out/dogterm.iconset"

for arch in aarch64 x86_64; do
  rustup target add "$arch-apple-darwin"
  cargo build --release --locked --target "$arch-apple-darwin"
done
lipo -create -output "$app/Contents/MacOS/dogterm" \
  target/{aarch64,x86_64}-apple-darwin/release/dogterm

sed "s/VERSAO/$version/" packaging/macos/Info.plist > "$app/Contents/Info.plist"
for size in 16 32 128 256 512; do
  for scale in 1 2; do
    suffix=$([ $scale = 2 ] && echo "@2x" || true)
    sips -z $((size * scale)) $((size * scale)) packaging/macos/dogterm.png \
      --out "$out/dogterm.iconset/icon_${size}x${size}$suffix.png" > /dev/null
  done
done
iconutil -c icns -o "$app/Contents/Resources/dogterm.icns" "$out/dogterm.iconset"

# Assinatura local: o Apple Silicon não executa nada sem assinatura.
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ln -s /Applications "$out/dmg/Applications"
hdiutil create -volname DogTerm -srcfolder "$out/dmg" -format UDZO -ov "$out/DogTerm.dmg"

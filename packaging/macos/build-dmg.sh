#!/usr/bin/env bash
# 打包 macOS .app 与 .dmg。用法：packaging/macos/build-dmg.sh [版本] [arm64 二进制] [x86_64 二进制]
set -euo pipefail
cd "$(dirname "$0")/../.."

VERSION="${1:-$(cargo pkgid | cut -d'#' -f2)}"
ARM_BIN="${2:-target/aarch64-apple-darwin/release/gpui-translator}"
X86_BIN="${3:-target/x86_64-apple-darwin/release/gpui-translator}"

APP="dist/gpui-translator.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

lipo -create "$ARM_BIN" "$X86_BIN" -output "$APP/Contents/MacOS/gpui-translator"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"

ICONSET="$(mktemp -d)/icon.iconset"
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z "$s" "$s" assets/icon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z "$d" "$d" assets/icon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/icon.icns"

# 没有 Apple 开发者证书，只能 ad-hoc 签名（Apple Silicon 上完全不签名的二进制无法启动）
codesign --force --deep --sign - "$APP"

STAGE="$(mktemp -d)"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
OUT="dist/gpui-translator-macos-universal.dmg"
hdiutil create -volname "gpui-translator $VERSION" -srcfolder "$STAGE" -ov -format UDZO "$OUT" >/dev/null
rm -rf "$STAGE"
echo "[OK] $OUT"

#!/usr/bin/env bash
# 打包 Linux AppImage。用法：packaging/linux/build-appimage.sh [输出文件] [二进制]
set -euo pipefail
cd "$(dirname "$0")/../.."

OUT="${1:-dist/gpui-translator-linux-x86_64.AppImage}"
BIN="${2:-target/x86_64-unknown-linux-gnu/release/gpui-translator}"
mkdir -p "$(dirname "$OUT")"

# GitHub runner 没有 FUSE，让 AppImage 工具自行解压运行
export APPIMAGE_EXTRACT_AND_RUN=1

LD="$(command -v linuxdeploy || true)"
if [ -z "$LD" ]; then
  LD="$(mktemp -d)/linuxdeploy.AppImage"
  curl -fsSL -o "$LD" https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage
  chmod +x "$LD"
fi

WORK="$(mktemp -d)"
# linuxdeploy 按文件名安装图标，需要与 .desktop 中 Icon= 一致
cp assets/icon-512.png "$WORK/gpui-translator.png"
"$LD" --appdir "$WORK/AppDir" --executable "$BIN" \
  --desktop-file packaging/linux/gpui-translator.desktop --icon-file "$WORK/gpui-translator.png" \
  --output appimage
mv ./*.AppImage "$OUT"
echo "[OK] $OUT"

#!/usr/bin/env bash
# Scales the icon sizes a package needs from images/icons/gluono_1024.png
# into gluono/gui/icons/, with Tauri's `cargo tauri icon`.
#
#   icons.sh
#
# Writes 32x32, 48x48, 64x64, 128x128, 256x256 and 512x512 PNG files, and
# the names macOS reads as twice a size: 32x32@2x (64), 128x128@2x (256),
# 256x256@2x (512) and 512x512@2x, gluono_1024.png unchanged. The 16 px
# icon is images/icons/gluono_16.png itself, and nothing is scaled to it.
set -euo pipefail

cd "$(dirname "$0")/../.."
source=images/icons
out=gluono/gui/icons

rm -rf "$out"
mkdir -p "$out"
cargo tauri icon "$source/gluono_1024.png" --png 32,48,64,128,256,512 -o "$out"
cp "$out/64x64.png" "$out/32x32@2x.png"
cp "$out/256x256.png" "$out/128x128@2x.png"
cp "$out/512x512.png" "$out/256x256@2x.png"
cp "$source/gluono_1024.png" "$out/512x512@2x.png"

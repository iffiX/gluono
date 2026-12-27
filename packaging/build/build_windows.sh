#!/usr/bin/env bash
# Builds the Windows package on Windows, in Git for Windows' bash: an MSI
# for the whole machine from windows_msi.wxs, with gluono_gui.exe,
# gluono.exe and gluonow.exe beside it and the Start menu entry, named as a
# release names it. The MSI's actions run windows_programs.ps1, written
# into a copy of windows_msi.wxs in gluono/gui/binaries/ as UTF-8 in base64.
#
#   build_windows.sh <output directory>
#
# Writes gluono_<version>_windows_x86_64.msi into the directory. Needs the
# MSVC build tools and the Tauri command line (tauri_cli.sh), which
# downloads WiX 3.14.1 at its first bundle.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"
TRIPLE=x86_64-pc-windows-msvc

[[ $# -eq 1 ]] || { sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
mkdir -p "$1"
output="$(cd "$1" && pwd)"
version="$("$HERE/release_version.sh")"
target="${CARGO_TARGET_DIR:-$CHECKOUT/target}"
export RUSTFLAGS="--remap-path-prefix=$(cygpath -w "$CHECKOUT")=gluono --remap-path-prefix=$(cygpath -w "${CARGO_HOME:-$HOME/.cargo}")=cargo"
cd "$CHECKOUT"
cargo build --release --locked -p gluono --target "$TRIPLE"
"$HERE/build_windowless.sh" "$target/$TRIPLE/release" --release --locked --target "$TRIPLE"
mkdir -p gluono/gui/binaries
cp "$target/$TRIPLE/release/gluono.exe" "gluono/gui/binaries/gluono-$TRIPLE.exe"
cp "$target/$TRIPLE/release/gluonow.exe" "gluono/gui/binaries/gluonow-$TRIPLE.exe"
"$HERE/icons.sh"
script="$(base64 -w 0 "$HERE/windows_programs.ps1")"
sed "s|@GLUONO_PROGRAMS_SCRIPT@|$script|" "$HERE/windows_msi.wxs" > gluono/gui/binaries/windows_msi.wxs
# LICENSE lies beside the programs in the install folder.
cargo tauri build --ci --target "$TRIPLE" --bundles msi \
    --config packaging/build/tauri_bundle.json \
    --config '{"bundle": {"windows": {"wix": {"template": "binaries/windows_msi.wxs"}}}}' \
    --config '{"bundle": {"externalBin": ["binaries/gluono", "binaries/gluonow"]}}' \
    --config '{"bundle": {"resources": {"../../LICENSE": "LICENSE"}}}' -- --locked
cp "$target/$TRIPLE/release/bundle/msi/Gluono_${version}_x64_en-US.msi" \
    "$output/gluono_${version}_windows_x86_64.msi"

#!/usr/bin/env bash
# Builds the macOS package on a Mac: Gluono.app with gluono_gui and gluono
# beside it in Contents/MacOS, each a universal program for Apple silicon
# and Intel, signed ad hoc, in a disk image named as a release names it.
#
#   build_macos.sh <output directory>
#
# Writes gluono_<version>_macos_universal.dmg into the directory. Needs the
# Xcode command line tools and the Tauri command line (tauri_cli.sh). The
# caller's RUSTFLAGS come before the build's own.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"
TRIPLES=(aarch64-apple-darwin x86_64-apple-darwin)

[[ $# -eq 1 ]] || { sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
mkdir -p "$1"
output="$(cd "$1" && pwd)"
version="$("$HERE/release_version.sh")"
target="${CARGO_TARGET_DIR:-$CHECKOUT/target}"
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=$CHECKOUT=gluono --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo"
cd "$CHECKOUT"
rustup target add "${TRIPLES[@]}"
# tauri-build checks each architecture's gluono, and the bundler takes the
# universal one.
mkdir -p gluono/gui/binaries
# One cargo for both architectures, which links them at the same time.
cargo build --release --locked -p gluono "${TRIPLES[@]/#/--target=}"
programs=()
for triple in "${TRIPLES[@]}"; do
    programs+=("$target/$triple/release/gluono")
    cp "$target/$triple/release/gluono" "gluono/gui/binaries/gluono-$triple"
done
lipo -create -output gluono/gui/binaries/gluono-universal-apple-darwin "${programs[@]}"
"$HERE/icons.sh"
# The bundler packs these into the icns: a file named @2x is twice its size.
cargo tauri build --ci --target universal-apple-darwin --bundles app,dmg \
    --config packaging/build/tauri_bundle.json \
    --config packaging/build/tauri_bundle_macos.json -- --locked
cp "$target/universal-apple-darwin/release/bundle/dmg/Gluono_${version}_universal.dmg" \
    "$output/gluono_${version}_macos_universal.dmg"

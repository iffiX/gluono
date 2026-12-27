#!/usr/bin/env bash
# Builds the Linux desktop packages, the deb and the rpm, on Ubuntu 22.04 in
# a container of linux.Dockerfile, and names them as a release names them.
#
#   build_linux.sh <output directory>
#
# Writes gluono_<version>_linux_x86_64.deb and .rpm into the directory. Each
# holds gluono_gui, gluono beside it in /usr/bin, the desktop entry and the
# icon. The image is <prefix>-linux:<rust version>, with the prefix
# $GLUONO_BUILD_PREFIX, else gluono-build, and it is built when missing. The
# container runs as this account, with the checkout and the target
# directory ($CARGO_TARGET_DIR, else target/ of the checkout) mounted at
# their own paths, and is removed when the build ends. $GLUONO_BUILD_CPUSET, when
# set, is the CPUs the image's build and the container run on, and
# $CARGO_BUILD_JOBS, $GLUONO_GOOGLE_CLIENT_ID and $GLUONO_GOOGLE_CLIENT_SECRET
# reach cargo inside.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"
TRIPLE=x86_64-unknown-linux-gnu

usage() {
    sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

# The build itself, inside the container.
build_inside() {
    local output="$1" version
    version="$("$HERE/release_version.sh")"
    export RUSTFLAGS="--remap-path-prefix=$CHECKOUT=gluono --remap-path-prefix=$CARGO_HOME=cargo"
    cd "$CHECKOUT"
    cargo build --release --locked -p gluono --target "$TRIPLE"
    mkdir -p gluono/gui/binaries
    cp "$CARGO_TARGET_DIR/$TRIPLE/release/gluono" "gluono/gui/binaries/gluono-$TRIPLE"
    "$HERE/icons.sh"
    cargo tauri build --ci --target "$TRIPLE" --bundles deb,rpm \
        --config packaging/build/tauri_bundle.json -- --locked
    local bundle="$CARGO_TARGET_DIR/$TRIPLE/release/bundle"
    mkdir -p "$output"
    cp "$bundle/deb/Gluono_${version}_amd64.deb" "$output/gluono_${version}_linux_x86_64.deb"
    cp "$bundle/rpm/Gluono-${version}-1.x86_64.rpm" "$output/gluono_${version}_linux_x86_64.rpm"
}

if [[ "${1:-}" == --inside ]]; then
    build_inside "$2"
    exit 0
fi
[[ $# -eq 1 ]] || usage
mkdir -p "$1"
output="$(cd "$1" && pwd)"
target="${CARGO_TARGET_DIR:-$CHECKOUT/target}"
mkdir -p "$target"
rust_version="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$CHECKOUT/rust-toolchain.toml")"
image="${GLUONO_BUILD_PREFIX:-gluono-build}-linux:$rust_version"
cpus=()
[[ -z "${GLUONO_BUILD_CPUSET:-}" ]] || cpus=(--cpuset-cpus "$GLUONO_BUILD_CPUSET")
jobs=()
[[ -z "${CARGO_BUILD_JOBS:-}" ]] || jobs=(-e "CARGO_BUILD_JOBS=$CARGO_BUILD_JOBS")
# The Google client reaches cargo inside by its names alone, so its values
# are on no command line.
client=()
for name in GLUONO_GOOGLE_CLIENT_ID GLUONO_GOOGLE_CLIENT_SECRET; do
    [[ -z "${!name:-}" ]] || client+=(-e "$name")
done
container="${GLUONO_BUILD_PREFIX:-gluono-build}-linux"
if ! docker image inspect "$image" >/dev/null 2>&1; then
    docker build "${cpus[@]}" -f "$HERE/linux.Dockerfile" --build-arg "RUST_VERSION=$rust_version" \
        -t "$image" "$HERE"
fi
docker rm -f "$container" >/dev/null 2>&1 || true
docker run --rm "${cpus[@]}" --name "$container" --user "$(id -u):$(id -g)" \
    -v "$CHECKOUT:$CHECKOUT" -v "$target:$target" -v "$output:$output" \
    -e "CARGO_TARGET_DIR=$target" -e "CARGO_HOME=$target/cargo_home" -e "HOME=/tmp" \
    -e "PATH=/usr/local/cargo/bin:/usr/local/bin:/usr/bin:/bin" -e "RUSTUP_TOOLCHAIN=$rust_version" \
    ${jobs[@]+"${jobs[@]}"} ${client[@]+"${client[@]}"} -w "$CHECKOUT" "$image" "$HERE/build_linux.sh" --inside "$output"

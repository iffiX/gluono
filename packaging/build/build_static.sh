#!/usr/bin/env bash
# Builds the headless package: gluono alone, linked statically against musl
# in a container of rust:<rust version>-alpine, for this machine's
# architecture, and packed as a release names it.
#
#   build_static.sh <output directory>
#
# Writes gluono_<version>_linux_<x86_64|aarch64>.tar.gz into the directory,
# holding the one file gluono. The image is <prefix>-static:<rust version>,
# with the prefix $GLUONO_BUILD_PREFIX, else gluono-build, and it is built
# when missing. The container runs as this account, with the checkout and
# the target directory ($CARGO_TARGET_DIR, else target/ of the checkout)
# mounted at their own paths, and is removed when the build ends.
# $GLUONO_BUILD_CPUSET, when set, is the CPUs the image's build and the container
# run on, and $CARGO_BUILD_JOBS, $GLUONO_GOOGLE_CLIENT_ID and
# $GLUONO_GOOGLE_CLIENT_SECRET reach cargo inside.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"

usage() {
    sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

# The build itself, inside the container.
build_inside() {
    local output="$1" version arch triple
    version="$("$HERE/release_version.sh")"
    arch="$(uname -m)"
    triple="$arch-unknown-linux-musl"
    export RUSTFLAGS="--remap-path-prefix=$CHECKOUT=gluono --remap-path-prefix=$CARGO_HOME=cargo"
    cd "$CHECKOUT"
    cargo build --release --locked -p gluono --target "$triple"
    local program="$CARGO_TARGET_DIR/$triple/release/gluono"
    if ldd "$program" 2>/dev/null | grep -q '=>'; then
        echo "$program links a shared library" >&2
        exit 1
    fi
    mkdir -p "$output"
    tar -czf "$output/gluono_${version}_linux_${arch}.tar.gz" -C "$(dirname "$program")" \
        --owner=0 --group=0 gluono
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
image="${GLUONO_BUILD_PREFIX:-gluono-build}-static:$rust_version"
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
container="${GLUONO_BUILD_PREFIX:-gluono-build}-static"
if ! docker image inspect "$image" >/dev/null 2>&1; then
    docker build "${cpus[@]}" -t "$image" --build-arg "RUST_VERSION=$rust_version" - <<'DOCKERFILE'
ARG RUST_VERSION
FROM rust:${RUST_VERSION}-alpine
RUN apk add --no-cache bash tar musl-dev
DOCKERFILE
fi
docker rm -f "$container" >/dev/null 2>&1 || true
docker run --rm "${cpus[@]}" --name "$container" --user "$(id -u):$(id -g)" \
    -v "$CHECKOUT:$CHECKOUT" -v "$target:$target" -v "$output:$output" \
    -e "CARGO_TARGET_DIR=$target" -e "CARGO_HOME=$target/cargo_home_static" -e "HOME=/tmp" \
    -e "PATH=/usr/local/cargo/bin:/usr/local/bin:/usr/bin:/bin" -e "RUSTUP_TOOLCHAIN=$rust_version" \
    ${jobs[@]+"${jobs[@]}"} ${client[@]+"${client[@]}"} -w "$CHECKOUT" "$image" "$HERE/build_static.sh" --inside "$output"

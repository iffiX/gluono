#!/usr/bin/env bash
# The window program's checks on Linux, in a container that has the web
# view's development files (gui.Dockerfile).
#
#   gui_check.sh <NNN> <step>...     build the image when missing, run steps
#
# The steps, in the order given:
#
#   clippy    cargo clippy -p gluono_gui --all-targets -D warnings
#   test      cargo test -p gluono_gui: every test that needs no display
#   window    the window under a virtual display, a window manager and a
#             session bus: cargo test -p gluono_gui --test window --ignored,
#             with the screenshots in $GLUONO_SCREENSHOT_DIR when it is set
#   page      the real page: gluono_gui against gluono --dev serve under a
#             virtual display (gui/page_session.sh), with the screenshots
#             in $GLUONO_SCREENSHOT_DIR when it is set
#   windows   cargo clippy of both crates for x86_64-pc-windows-gnu
#   build     cargo build -p gluono -p gluono_gui
#
# The container runs as this account, with the checkout, RUSTUP_HOME and
# CARGO_HOME mounted at their own paths. Its target directory is
# $GLUONO_GUI_TARGET_DIR, else target-gui/ beside CARGO_TARGET_DIR, else
# target-gui/ in the checkout. The image is glu<NNN>-gui:lab, and the
# container glu<NNN>-gui-check is removed when the steps end.
# $GLUONO_LAB_CPUSET, when set, is the CPUs the image's build and the
# container run on.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"

usage() {
    sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

[[ $# -ge 2 && "$1" =~ ^[0-9]{3}$ ]] || usage
round="$1"
shift
: "${RUSTUP_HOME:?set RUSTUP_HOME}"
: "${CARGO_HOME:?set CARGO_HOME}"
image="glu${round}-gui:lab"
container="glu${round}-gui-check"
if [[ -n "${GLUONO_GUI_TARGET_DIR:-}" ]]; then
    target="$GLUONO_GUI_TARGET_DIR"
elif [[ -n "${CARGO_TARGET_DIR:-}" ]]; then
    target="$(dirname "$CARGO_TARGET_DIR")/target-gui"
else
    target="$CHECKOUT/target-gui"
fi
mkdir -p "$target"

cpus=()
[[ -z "${GLUONO_LAB_CPUSET:-}" ]] || cpus=(--cpuset-cpus "$GLUONO_LAB_CPUSET")
if ! docker image inspect "$image" >/dev/null 2>&1; then
    echo "building $image" >&2
    docker build -q "${cpus[@]}" -f "$HERE/gui.Dockerfile" -t "$image" "$HERE" >/dev/null
fi

mounts=(-v "$CHECKOUT:$CHECKOUT" -v "$RUSTUP_HOME:$RUSTUP_HOME" -v "$CARGO_HOME:$CARGO_HOME"
    -v "$target:$target")
environment=(-e "RUSTUP_HOME=$RUSTUP_HOME" -e "CARGO_HOME=$CARGO_HOME"
    -e "CARGO_TARGET_DIR=$target" -e "PATH=$CARGO_HOME/bin:/usr/local/bin:/usr/bin:/bin"
    -e "HOME=/tmp/home" -e "WEBKIT_DISABLE_DMABUF_RENDERER=1" -e "LIBGL_ALWAYS_SOFTWARE=1")
if [[ -n "${GLUONO_SCREENSHOT_DIR:-}" ]]; then
    mkdir -p "$GLUONO_SCREENSHOT_DIR"
    mounts+=(-v "$GLUONO_SCREENSHOT_DIR:/screenshots")
    environment+=(-e "GLUONO_TEST_SCREENSHOT_DIR=/screenshots")
fi

docker rm -f "$container" >/dev/null 2>&1 || true
trap 'docker rm -f "$container" >/dev/null 2>&1 || true' EXIT
docker run -d "${cpus[@]}" --name "$container" --label "gluono.lab=glu${round}" \
    --user "$(id -u):$(id -g)" -w "$CHECKOUT" "${mounts[@]}" "${environment[@]}" \
    "$image" sleep infinity >/dev/null
docker exec "$container" mkdir -p /tmp/home

run() {
    docker exec "$container" bash -c "$1"
}

for step in "$@"; do
    echo
    echo "== $step"
    started=$SECONDS
    case "$step" in
        clippy) run "cargo clippy -p gluono_gui --all-targets -- -D warnings" ;;
        test) run "cargo test -p gluono_gui" ;;
        build) run "cargo build -p gluono -p gluono_gui" ;;
        windows)
            run "rustup target list --installed | grep -qx x86_64-pc-windows-gnu"
            run "cargo clippy -p gluono -p gluono_gui --all-targets \
                --target x86_64-pc-windows-gnu -- -D warnings"
            ;;
        window)
            run "cargo test -p gluono_gui --test window --no-run"
            run "dbus-run-session -- xvfb-run -a -s '-screen 0 1280x1024x24' \
                bash $HERE/gui/window_session.sh"
            ;;
        page)
            run "cargo build -p gluono -p gluono_gui"
            run "dbus-run-session -- xvfb-run -a -s '-screen 0 1280x1024x24' \
                bash $HERE/gui/page_session.sh"
            ;;
        *) usage ;;
    esac
    echo "== $step: $((SECONDS - started)) s"
done

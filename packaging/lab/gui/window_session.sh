#!/usr/bin/env bash
# The desktop session the window tests run in: openbox on the virtual
# display xvfb-run opened, then the tests that need a display. gui_check.sh
# runs it inside the container.
set -euo pipefail

openbox >/dev/null 2>&1 &
manager=$!
trap 'kill "$manager" 2>/dev/null || true' EXIT
deadline=$((SECONDS + 10))
until wmctrl -m >/dev/null 2>&1; do
    if ((SECONDS >= deadline)); then
        echo "openbox: not ready after 10 s" >&2
        exit 1
    fi
    sleep 0.2
done
cargo test -p gluono_gui --test window -- --ignored --test-threads 1 --nocapture

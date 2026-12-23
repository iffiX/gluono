#!/usr/bin/env bash
# Installs the Tauri command line that bundles the window program, at the
# version pinned here, with the cargo on PATH.
#
#   tauri_cli.sh [<root>]     into <root>/bin, else into CARGO_HOME/bin
#
# A cargo-tauri of the pinned version already on PATH is kept.
set -euo pipefail

TAURI_CLI_VERSION=2.13.1

[[ $# -le 1 ]] || { sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
if [[ "$(cargo tauri --version 2>/dev/null || true)" == "tauri-cli $TAURI_CLI_VERSION" ]]; then
    exit 0
fi
if [[ $# -eq 0 ]]; then
    cargo install tauri-cli --version "$TAURI_CLI_VERSION" --locked
else
    cargo install tauri-cli --version "$TAURI_CLI_VERSION" --locked --root "$1"
fi

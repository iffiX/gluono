#!/usr/bin/env bash
# Tells whether a built gluono has the Google client compiled in, from its
# answer to `gluono storage sign-in` of a storage that does not exist. A
# build without the client refuses with `drive_client_missing` before it
# reads anything; a build with it refuses with `storage_unknown`. The check
# prints neither value of the client and reaches no network.
#
#   client_check.sh <gluono> [--dev <scratch directory>]
#
# --dev runs the program on a new --dev root in the scratch directory, set
# up with `gluono --dev init` first, for a program that is not installed.
# With GLUONO_GOOGLE_CLIENT_REQUIRED=true, as a tagged release sets it, a
# build without the client fails the check; otherwise it passes and says so.
set -euo pipefail

usage() {
    sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

[[ $# -eq 1 || ($# -eq 3 && "$2" == --dev) ]] || usage
program="$1"
storage=gluono-check-no-such-storage
dev=()
if [[ $# -eq 3 ]]; then
    mkdir -p "$3"
    export GLUONO_DEV_ROOT="$(cd "$3" && pwd)/dev"
    export GIT_CONFIG_GLOBAL="$GLUONO_DEV_ROOT/gitconfig"
    mkdir -p "$GLUONO_DEV_ROOT"
    "$program" --dev init --yes > /dev/null
    dev=(--dev)
fi
answer="$("$program" ${dev[@]+"${dev[@]}"} storage sign-in "$storage" 2>&1 || true)"
case "$answer" in
    *"has no client of the Google app"*)
        if [[ "${GLUONO_GOOGLE_CLIENT_REQUIRED:-}" == true ]]; then
            echo "the program has no Google client, and a tagged release needs one:" \
                "the repository's secrets GLUONO_GOOGLE_CLIENT_ID and GLUONO_GOOGLE_CLIENT_SECRET did not reach the build" >&2
            exit 1
        fi
        echo "the program has no Google client: this run had no secrets GLUONO_GOOGLE_CLIENT_ID and GLUONO_GOOGLE_CLIENT_SECRET, and its Google Drive storages refuse with drive_client_missing"
        ;;
    *"has no storage named $storage"*)
        echo "the program has the Google client"
        ;;
    *)
        echo "unexpected answer of storage sign-in: $answer" >&2
        exit 1
        ;;
esac

#!/usr/bin/env bash
# The trash suite: a clean of E8's history, a restore, the purge, the list
# of a clean and of the trash, the emptying of the trash, and downloads that
# take 1,000 objects back, of gluono/core/tests/lfs_trash.rs, against the
# lab's MinIO with both addressing styles, and against the lab's OpenSSH
# server with the accounts user and limited, from inside m1.
#
#   trash_check.sh lab <NNN> [old|new]   against the MinIO and the sftp
#                                        host of `lab.sh up <NNN>
#                                        <variant>`, new when none is named
#   trash_check.sh drive                 against the Google Drive account
#                                        the environment names, as
#                                        storage_check.sh drive reads it
#
# Each run writes its objects under a prefix gluono-trash-<random>/atlas of the
# bucket `gluono` or of the account's storage, and deletes them at its end.
# The purge acts on the whole trash, so the suite runs against the lab alone.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"

usage() {
    sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

step() {
    echo "== $*" >&2
}

# Prints the path of the built test program of a file of gluono/core/tests/,
# lfs_trash when none is named.
build() {
    local test="${1:-lfs_trash}"
    (cd "$CHECKOUT" && cargo test -q -p gluono --test "$test" --no-run --message-format=json) |
        TEST="$test" python3 -I -c 'import json,os,sys
for line in sys.stdin:
    m = json.loads(line)
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["target"]["name"] == os.environ["TEST"]:
        print(m["executable"])'
}

lab() {
    local round="$1" variant="$2"
    local m1="glu${round}-${variant}-m1"
    docker inspect "$m1" "glu${round}-${variant}-minio" "glu${round}-${variant}-sftp" >/dev/null
    step "build"
    docker cp "$(build)" "$m1:/tmp/lfs_trash"
    local style
    for style in true false; do
        step "path style $style: clean, restore, purge, list, empty"
        docker exec -e GLUONO_TEST_S3_ENDPOINT=http://minio:9000 -e GLUONO_TEST_S3_BUCKET=gluono \
            -e GLUONO_TEST_S3_REGION=us-east-1 -e GLUONO_TEST_S3_PATH_STYLE="$style" \
            -e GLUONO_TEST_S3_ACCESS_KEY_ID=gluono -e GLUONO_TEST_S3_SECRET_ACCESS_KEY=12345678 \
            "$m1" /tmp/lfs_trash --ignored --nocapture --test-threads=1
    done
    local account path
    local host_key
    host_key="$(docker exec "$m1" sh -c 'ssh-keyscan -t ed25519 sftp 2>/dev/null | grep -v "^#" | cut -d" " -f2-3')"
    for account in user:/srv/gluono limited:/srv/limited; do
        path="${account#*:}"
        account="${account%%:*}"
        step "sftp account $account: clean, restore, purge, list, empty"
        docker exec -e GLUONO_TEST_SFTP_HOST=sftp -e GLUONO_TEST_SFTP_USER="$account" \
            -e GLUONO_TEST_SFTP_PATH="$path" -e GLUONO_TEST_SFTP_PASSWORD=123 \
            -e GLUONO_TEST_SFTP_HOST_KEY="$host_key" \
            "$m1" /tmp/lfs_trash --ignored --nocapture --test-threads=1
    done
    docker exec "$m1" rm -f /tmp/lfs_trash
    step "lab: every case passed"
}

drive() {
    local name
    for name in CLIENT_ID CLIENT_SECRET REFRESH_TOKEN; do
        [[ -n "$(printenv "GLUONO_TEST_DRIVE_$name" || true)" ]] ||
            { echo "GLUONO_TEST_DRIVE_$name is not set" >&2; exit 2; }
    done
    step "build"
    local suite sweep
    suite="$(build)"
    sweep="$(build backends_google_drive)"
    step "Google Drive: clean, restore, purge, list, empty, take back"
    "$suite" --ignored --nocapture --test-threads=1
    step "no test folder is left"
    "$sweep" --ignored --exact real_no_test_folder_is_left --nocapture --test-threads=1
    step "drive: every case passed"
}

if [[ $# -eq 1 && "$1" == drive ]]; then
    drive
    exit 0
fi
[[ ($# -eq 2 || $# -eq 3) && "$1" == lab && "$2" =~ ^[0-9]{3}$ ]] || usage
variant="${3:-new}"
[[ "$variant" == old || "$variant" == new ]] || usage
lab "$2" "$variant"

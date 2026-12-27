#!/usr/bin/env bash
# The storage suite: the S3 kind's tests of gluono/core/tests/backends_s3.rs, a
# signed GET and PUT used by curl, the SFTP kind's tests of
# gluono/core/tests/backends_sftp.rs, and `gluono storage add`, `list` and
# `forget` as a built program, after `gluono --dev init`.
#
#   storage_check.sh lab <NNN>   against the MinIO and the sftp host of
#                                `lab.sh up <NNN> new`, from inside m1, with
#                                curl on m2
#   storage_check.sh env         against the storage the environment names,
#                                from this machine
#   storage_check.sh drive       the Google Drive kind's tests of
#                                gluono/core/tests/backends_google_drive.rs
#                                against the account the environment names
#
# `env` reads the storage from GLUONO_TEST_S3_ENDPOINT, _BUCKET, _REGION,
# _PATH_STYLE (true or false), _ACCESS_KEY_ID and _SECRET_ACCESS_KEY, and
# runs the large upload when GLUONO_TEST_S3_BIG_BYTES is set. A key is read
# from the environment alone: set it from a file by shell substitution,
#
#   GLUONO_TEST_S3_SECRET_ACCESS_KEY="$(cat <key-file>)" storage_check.sh env
#
# `drive` reads the client from GLUONO_TEST_DRIVE_CLIENT_ID and
# _CLIENT_SECRET, and the sign-in from _REFRESH_TOKEN, each set from a file
# by shell substitution. Its tests work in folders named gluono-test- and a
# random part at the top of My Drive, and its last step deletes every such
# folder the client sees and shows that none is left.
#
# Every object the suite writes is under a key starting with gluono-lab-, and
# the suite deletes each one it wrote. The signed PUT sends 200 MB.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"
SIGNED_PUT_BYTES=200000000
LAB_BIG_BYTES=5500000000
SFTP_BIG_BYTES=1073741824
SFTP_AT_ONCE_BYTES=67108864

usage() {
    sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

step() {
    echo "== $*" >&2
}

# Prints the path of the built test program of a file of gluono/core/tests/,
# backends_s3 when none is named.
build() {
    local test="${1:-backends_s3}"
    (cd "$CHECKOUT" && cargo build -q -p gluono)
    (cd "$CHECKOUT" && cargo test -q -p gluono --test "$test" --no-run --message-format=json) |
        TEST="$test" python3 -I -c 'import json,os,sys
for line in sys.stdin:
    m = json.loads(line)
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["target"]["name"] == os.environ["TEST"]:
        print(m["executable"])'
}

gluono_program() {
    echo "${CARGO_TARGET_DIR:-$CHECKOUT/target}/debug/gluono"
}

# The tests every run takes, in order.
suite_names=(
    every_operation_of_an_object
    the_check_leaves_nothing_in_gluono_s_check_folder
    the_check_deletes_a_check_object_a_day_older_than_its_own
    a_wrong_key_keeps_the_provider_code_and_no_secret
    small_objects_go_in_parts_below_a_lowered_threshold
    a_list_of_2500_objects_pages_through_them_all
    an_expired_signed_address_is_refused
)

lab() {
    local round="$1"
    local p="glu${round}-new"
    local m1="$p-m1" m2="$p-m2"
    docker inspect "$m1" "$m2" "$p-minio" >/dev/null
    step "build"
    local suite
    suite="$(build)"
    docker cp "$suite" "$m1:/tmp/backends_s3"
    docker cp "$(gluono_program)" "$m1:/tmp/gluono"
    local shared=/srv/git/gluono-lab-signed
    docker exec "$m1" mkdir -p "$shared"
    local style
    for style in true false; do
        local environment=(
            -e GLUONO_TEST_S3_ENDPOINT=http://minio:9000 -e GLUONO_TEST_S3_BUCKET=gluono
            -e GLUONO_TEST_S3_REGION=us-east-1 -e GLUONO_TEST_S3_PATH_STYLE="$style"
            -e GLUONO_TEST_S3_ACCESS_KEY_ID=gluono -e GLUONO_TEST_S3_SECRET_ACCESS_KEY=12345678
            -e GLUONO_TEST_S3_SIGNED_DIR="$shared" -e GLUONO_TEST_S3_BIG_BYTES="$LAB_BIG_BYTES"
        )
        local name
        for name in "${suite_names[@]}"; do
            step "path style $style: $name"
            docker exec "${environment[@]}" "$m1" /tmp/backends_s3 --ignored --exact "$name" --nocapture --test-threads=1
        done
        step "path style $style: signed GET and a signed PUT of $SIGNED_PUT_BYTES bytes from m2"
        docker exec "${environment[@]}" "$m1" /tmp/backends_s3 --ignored --exact signed_addresses_prepare --test-threads=1
        docker exec "$m2" bash -c "set -e
            curl -fsS -o /tmp/get \"\$(cat $shared/get_address)\"
            test \"\$(sha256sum /tmp/get | cut -d' ' -f1)\" = \"\$(cat $shared/get_sha256)\"
            echo 'signed get: sha256 matches'
            head -c $SIGNED_PUT_BYTES /dev/urandom > /tmp/put
            sha256sum /tmp/put | cut -d' ' -f1 > $shared/put_sha256
            start=\$(date +%s%N)
            curl -fsS -T /tmp/put \"\$(cat $shared/put_address)\"
            echo \"signed put: $SIGNED_PUT_BYTES bytes in \$(( (\$(date +%s%N) - start) / 1000000 )) ms\"
            rm -f /tmp/get /tmp/put"
        docker exec "${environment[@]}" "$m1" /tmp/backends_s3 --ignored --exact signed_addresses_verify --nocapture --test-threads=1
        if [[ "$style" == true ]]; then
            step "path style $style: one object of $LAB_BIG_BYTES bytes"
            docker exec "${environment[@]}" "$m1" /tmp/backends_s3 --ignored --exact one_object_over_the_put_limit --nocapture --test-threads=1
        fi
    done
    step "gluono storage add, list and forget on m1"
    docker exec -i "$m1" bash -s <<'SCRIPT'
set -euo pipefail
export GLUONO_DEV_ROOT=/tmp/gluono-lab-dev LC_ALL=C
rm -rf "$GLUONO_DEV_ROOT" /tmp/gluono-lab-nas && mkdir -p /tmp/gluono-lab-nas
g=/tmp/gluono
$g --dev init --yes > /dev/null
printf '12345678\n' | $g --dev storage add --yes --kind s3 --provider minio --endpoint http://minio:9000 --bucket gluono --access-key-id gluono --name gluono-lab-minio
printf 'wrong\n' | $g --dev storage add --yes --kind s3 --provider minio --endpoint http://minio:9000 --bucket gluono --access-key-id gluono --name gluono-lab-wrong && exit 1
echo "== a check object of 2 days and one of 23 hours: the add deletes the first"
mkdir -p /tmp/gluono-lab-nas/_gluono/check
touch -d '2 days ago' /tmp/gluono-lab-nas/_gluono/check/00000000000000aa
touch -d '23 hours ago' /tmp/gluono-lab-nas/_gluono/check/00000000000000bb
$g --dev storage add --yes --kind directory --path /tmp/gluono-lab-nas --name gluono-lab-nas
test "$(ls /tmp/gluono-lab-nas/_gluono/check)" = 00000000000000bb
rm -r /tmp/gluono-lab-nas/_gluono
$g --dev storage add --yes --kind directory --path /tmp/gluono-lab-missing --name gluono-lab-missing && exit 1
$g --dev storage list
grep -c 12345678 "$GLUONO_DEV_ROOT/config.json" && exit 1
grep -c 12345678 "$GLUONO_DEV_ROOT/secrets.json"
stat -c '%a %n' "$GLUONO_DEV_ROOT/secrets.json"
echo n | $g --dev storage forget gluono-lab-minio && exit 1
$g --dev storage forget --yes gluono-lab-minio
$g --dev storage forget --yes gluono-lab-nas
$g --dev storage list
rm -rf "$GLUONO_DEV_ROOT" /tmp/gluono-lab-nas
SCRIPT
    docker exec "$m1" rm -rf "$shared" /tmp/backends_s3
    docker inspect "$p-sftp" >/dev/null
    docker cp "$(build backends_sftp)" "$m1:/tmp/backends_sftp"
    local host_key run account path readonly sign_in
    host_key="$(docker exec "$m1" sh -c 'ssh-keyscan -t ed25519 sftp 2>/dev/null | grep -v "^#" | cut -d" " -f2-3')"
    # Each run: an account, its directory, a directory it cannot write in, and how it signs in.
    for run in user:/srv/gluono:/srv/readonly:password jailed:/data:/:password \
        user:/srv/gluono:/srv/readonly:passphrase limited:/srv/limited:/srv/readonly:key; do
        IFS=: read -r account path readonly sign_in <<< "$run"
        local sign_in_environment=(-e GLUONO_TEST_SFTP_PASSWORD= -e GLUONO_TEST_SFTP_KEY_FILE= -e GLUONO_TEST_SFTP_KEY_PASSPHRASE=)
        case "$sign_in" in
            password) sign_in_environment=(-e GLUONO_TEST_SFTP_PASSWORD=123 -e GLUONO_TEST_SFTP_KEY_FILE= -e GLUONO_TEST_SFTP_KEY_PASSPHRASE=) ;;
            passphrase) sign_in_environment=(-e GLUONO_TEST_SFTP_PASSWORD= -e GLUONO_TEST_SFTP_KEY_FILE=/home/user/.ssh/id_passphrase -e GLUONO_TEST_SFTP_KEY_PASSPHRASE=123) ;;
            key) sign_in_environment=(-e GLUONO_TEST_SFTP_PASSWORD= -e GLUONO_TEST_SFTP_KEY_FILE=/home/user/.ssh/id_ed25519 -e GLUONO_TEST_SFTP_KEY_PASSPHRASE=) ;;
        esac
        step "sftp account $account at $path, signed in by $sign_in: the suite of backends_sftp.rs"
        docker exec -e GLUONO_TEST_SFTP_HOST=sftp -e GLUONO_TEST_SFTP_USER="$account" \
            -e GLUONO_TEST_SFTP_PORT= -e GLUONO_TEST_SFTP_PATH="$path" -e GLUONO_TEST_SFTP_READONLY_PATH="$readonly" \
            -e GLUONO_TEST_SFTP_HOST_KEY="$host_key" -e GLUONO_TEST_SFTP_OTHER_KEY_FILE=/home/user/.ssh/id_other \
            "${sign_in_environment[@]}" \
            -e GLUONO_TEST_SFTP_BIG_BYTES="$SFTP_BIG_BYTES" -e GLUONO_TEST_SFTP_AT_ONCE_BYTES="$SFTP_AT_ONCE_BYTES" \
            "$m1" /tmp/backends_sftp --ignored --nocapture --test-threads=1
    done
    step "a check object of 2 days and one of 23 hours in the sftp account's directory"
    docker exec "$p-sftp" sh -c "set -e
        mkdir -p /srv/gluono/_gluono/check
        touch -d '2 days ago' /srv/gluono/_gluono/check/00000000000000aa
        touch -d '23 hours ago' /srv/gluono/_gluono/check/00000000000000bb
        chown -R user /srv/gluono/_gluono"
    step "gluono storage add, list, trust, export, import and forget of SFTP storages on m1"
    docker exec -i "$m1" bash -s <<'SCRIPT'
set -euo pipefail
export GLUONO_DEV_ROOT=/tmp/gluono-sftp-dev LC_ALL=C
rm -rf "$GLUONO_DEV_ROOT" /tmp/gluono-sftp-import
g=/tmp/gluono
$g --dev init --yes > /dev/null
echo "== a password, a key, a key with a passphrase"
printf '123\n' | $g --dev storage add --yes --kind sftp --host sftp --user user --path /srv/gluono
$g --dev storage add --yes --kind sftp --host sftp --user jailed --path /data --key-file ~/.ssh/id_ed25519 --name gluono-sftp-key
printf '123\n' | $g --dev storage add --yes --kind sftp --host sftp --user limited --path /srv/limited \
    --key-file ~/.ssh/id_passphrase --name gluono-sftp-passphrase
echo "== refusals"
printf 'wrong\n' | $g --dev storage add --yes --kind sftp --host sftp --user user --path /srv/gluono --name gluono-sftp-wrong && exit 1
$g --dev storage add --yes --kind sftp --host sftp --user user --path /srv/gluono --key-file ~/.ssh/id_other --name gluono-sftp-refused && exit 1
printf 'wrong\n' | $g --dev storage add --yes --kind sftp --host sftp --user user --path /srv/gluono \
    --key-file ~/.ssh/id_passphrase --name gluono-sftp-passphrase-wrong && exit 1
printf '123\n' | $g --dev storage add --yes --kind sftp --host sftp --user user --path /srv/gluono-sftp-missing --name gluono-sftp-missing && exit 1
printf '123\n' | $g --dev storage add --yes --kind sftp --host sftp --user user --path srv/gluono --name gluono-sftp-relative && exit 1
printf '123\n' | $g --dev storage add --yes --kind sftp --host sftp --user user --path /srv/readonly --name gluono-sftp-readonly && exit 1
printf '123\n' | $g --dev storage add --yes --kind sftp --host sftp --port 1 --user user --path /srv/gluono --name gluono-sftp-closed && exit 1
printf '123\n' | $g --dev storage add --yes --kind sftp --host gluono-sftp-no-such-host.invalid --user user --path /srv/gluono --name gluono-sftp-nohost && exit 1
echo "== an unknown host key: refused with --yes alone, added with --host-key"
mv ~/.ssh/known_hosts ~/.ssh/known_hosts.gluono-sftp
fingerprint="$(ssh-keyscan -t ed25519 sftp 2>/dev/null | ssh-keygen -lf - | cut -d' ' -f2)"
printf '123\n' | $g --dev storage add --yes --kind sftp --host sftp --user user --path /srv/gluono --name gluono-sftp-unknown 2> /tmp/gluono-sftp-unknown.txt && exit 1
cat /tmp/gluono-sftp-unknown.txt
grep -q "$fingerprint" /tmp/gluono-sftp-unknown.txt
printf '123\n' | $g --dev storage add --yes --kind sftp --host sftp --user user --path /srv/gluono --name gluono-sftp-unknown \
    --host-key "SHA256:gluono-sftp-wrong" && exit 1
printf '123\n' | $g --dev storage add --yes --kind sftp --host sftp --user user --path /srv/gluono --name gluono-sftp-unknown \
    --host-key "$fingerprint"
mv ~/.ssh/known_hosts.gluono-sftp ~/.ssh/known_hosts
echo "== a changed host key: refused, then trusted by its fingerprint"
other="$(cut -d' ' -f1,2 ~/.ssh/id_other.pub)"
held="$(grep -o '"host_key": "[^"]*"' "$GLUONO_DEV_ROOT/config.json" | head -n 1 | cut -d'"' -f4)"
sed -i "s|$held|$other|g" "$GLUONO_DEV_ROOT/config.json"
$g --dev storage list | tee /tmp/gluono-sftp-list.txt
grep -q "^gluono-sftp-key · sftp key · .* · unreachable: .*$fingerprint" /tmp/gluono-sftp-list.txt
$g --dev storage trust gluono-sftp-key --yes && exit 1
$g --dev storage trust gluono-sftp-key --host-key "SHA256:gluono-sftp-wrong" && exit 1
for name in sftp-sftp gluono-sftp-key gluono-sftp-passphrase gluono-sftp-unknown; do
    $g --dev storage trust "$name" --host-key "$fingerprint"
done
$g --dev storage trust gluono-sftp-key --host-key "$fingerprint"
$g --dev storage list | tee /tmp/gluono-sftp-list.txt
grep -q "^gluono-sftp-key · sftp key · .* · connected$" /tmp/gluono-sftp-list.txt
test "$(grep -c ' · connected$' /tmp/gluono-sftp-list.txt)" = 4
echo "== nothing secret in config.json"
grep -c '"sign_in"' "$GLUONO_DEV_ROOT/config.json"
grep -c 'PRIVATE KEY' "$GLUONO_DEV_ROOT/config.json" && exit 1
grep -c '"password":' "$GLUONO_DEV_ROOT/config.json" && exit 1
grep -c 'PRIVATE KEY' "$GLUONO_DEV_ROOT/secrets.json"
echo "== an export on this root, an import on another with no key file and no known_hosts"
printf 'Gluono-Export-Pass1\n' | $g --dev settings export --output /tmp/gluono-sftp-export.age
mv ~/.ssh ~/.ssh.gluono-sftp
GLUONO_DEV_ROOT=/tmp/gluono-sftp-import $g --dev init --yes > /dev/null
printf 'Gluono-Export-Pass1\n' | GLUONO_DEV_ROOT=/tmp/gluono-sftp-import $g --dev settings import /tmp/gluono-sftp-export.age --yes
GLUONO_DEV_ROOT=/tmp/gluono-sftp-import $g --dev storage list | tee /tmp/gluono-sftp-list.txt
test "$(grep -c ' · connected$' /tmp/gluono-sftp-list.txt)" = 4
mv ~/.ssh.gluono-sftp ~/.ssh
for name in sftp-sftp gluono-sftp-key gluono-sftp-passphrase gluono-sftp-unknown; do $g --dev storage forget --yes "$name"; done
$g --dev storage list
rm -rf "$GLUONO_DEV_ROOT" /tmp/gluono-sftp-import /tmp/gluono-sftp-export.age /tmp/gluono-sftp-*.txt
SCRIPT
    step "the first SFTP add deleted the check object of 2 days and kept the other"
    test "$(docker exec "$p-sftp" ls /srv/gluono/_gluono/check)" = 00000000000000bb
    docker exec "$p-sftp" rm -r /srv/gluono/_gluono
    docker exec "$m1" rm -f /tmp/backends_sftp /tmp/gluono
    step "lab: every case passed"
}

env_storage() {
    local name
    for name in ENDPOINT BUCKET REGION PATH_STYLE ACCESS_KEY_ID SECRET_ACCESS_KEY; do
        [[ -n "$(printenv "GLUONO_TEST_S3_$name" || true)" ]] ||
            { echo "GLUONO_TEST_S3_$name is not set" >&2; exit 2; }
    done
    step "build"
    local suite scratch
    suite="$(build)"
    scratch="$(mktemp -d)"
    trap 'rm -rf "$scratch"' EXIT
    export GLUONO_TEST_S3_SIGNED_DIR="$scratch"
    for name in "${suite_names[@]}"; do
        step "$name"
        "$suite" --ignored --exact "$name" --nocapture --test-threads=1
    done
    step "signed GET and a signed PUT of $SIGNED_PUT_BYTES bytes with curl"
    "$suite" --ignored --exact signed_addresses_prepare --test-threads=1
    curl -fsS -o "$scratch/get" "$(cat "$scratch/get_address")"
    test "$(sha256sum "$scratch/get" | cut -d' ' -f1)" = "$(cat "$scratch/get_sha256")"
    echo "signed get: sha256 matches"
    head -c "$SIGNED_PUT_BYTES" /dev/urandom > "$scratch/put"
    sha256sum "$scratch/put" | cut -d' ' -f1 > "$scratch/put_sha256"
    local start=$SECONDS
    curl -fsS -T "$scratch/put" "$(cat "$scratch/put_address")"
    echo "signed put: $SIGNED_PUT_BYTES bytes in $((SECONDS - start)) s"
    rm -f "$scratch/get" "$scratch/put"
    "$suite" --ignored --exact signed_addresses_verify --nocapture --test-threads=1
    if [[ -n "${GLUONO_TEST_S3_BIG_BYTES:-}" ]]; then
        step "one object of $GLUONO_TEST_S3_BIG_BYTES bytes"
        "$suite" --ignored --exact one_object_over_the_put_limit --nocapture --test-threads=1
    fi
    step "gluono storage add, list and forget"
    local g style_flag=()
    g="$(gluono_program)"
    [[ "$GLUONO_TEST_S3_PATH_STYLE" == true ]] && style_flag=(--path-style)
    export GLUONO_DEV_ROOT="$scratch/dev" LC_ALL=C
    "$g" --dev init --yes > /dev/null
    printf '%s\n' "$GLUONO_TEST_S3_SECRET_ACCESS_KEY" | "$g" --dev storage add --yes --kind s3 --provider s3 \
        --endpoint "$GLUONO_TEST_S3_ENDPOINT" --region "$GLUONO_TEST_S3_REGION" \
        --bucket "$GLUONO_TEST_S3_BUCKET" "${style_flag[@]}" \
        --access-key-id "$GLUONO_TEST_S3_ACCESS_KEY_ID" --name gluono-lab-env
    "$g" --dev storage list
    "$g" --dev storage forget --yes gluono-lab-env
    step "env: every case passed"
}

drive() {
    local name
    for name in CLIENT_ID CLIENT_SECRET REFRESH_TOKEN; do
        [[ -n "$(printenv "GLUONO_TEST_DRIVE_$name" || true)" ]] ||
            { echo "GLUONO_TEST_DRIVE_$name is not set" >&2; exit 2; }
    done
    step "build"
    local suite
    suite="$(build backends_google_drive)"
    step "the Google Drive kind's tests against the account"
    "$suite" --ignored --skip real_no_test_folder_is_left --nocapture --test-threads=1
    step "no test folder is left"
    "$suite" --ignored --exact real_no_test_folder_is_left --nocapture --test-threads=1
    step "drive: every case passed"
}

[[ $# -ge 1 ]] || usage
case "$1" in
    lab)
        [[ $# -eq 2 && "$2" =~ ^[0-9]{3}$ ]] || usage
        lab "$2"
        ;;
    env)
        [[ $# -eq 1 ]] || usage
        env_storage
        ;;
    drive)
        [[ $# -eq 1 ]] || usage
        drive
        ;;
    *)
        usage
        ;;
esac

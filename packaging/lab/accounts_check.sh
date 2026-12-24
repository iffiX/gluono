#!/usr/bin/env bash
# Two accounts of one machine, each with its own Gluono: real git and
# git-lfs in one lab machine, its accounts `user` and `second`.
#
#   accounts_check.sh <NNN> <old|new> [<base program>]
#
# It builds the program on this machine and starts the container
# glu<NNN>-<variant>-accounts from machine.Dockerfile, with no service
# manager. Each account writes the site github.com of account lab with the
# token lab-token, runs `gluono install --yes`, adds its own directory storage
# lab-nas, pushes a repository with configure_push.sh, and clones it again
# with `gluono repo clone`. The first account's service takes 23245, and the
# second's moves to 23247 with the rewrite in its git file. The checks print
# one PASS or FAIL line each.
#
# With a base program, the first account installs it first, keeps its git
# file, uninstalls it and removes its log. Its git file under this program is
# compared with that one byte for byte.
#
# GLUONO_LAB_CPUSET, when set, is the containers' --cpuset-cpus. The
# container is removed when the check ends, whether it passed or not.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"

usage() {
    sed -n '2,5p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

[[ $# -ge 2 && "$1" =~ ^[0-9]{3}$ && ( "$2" == old || "$2" == new ) ]] || usage
round="$1"
variant="$2"
base="${3:-}"
image="glu${round}-machine:${variant}"
container="glu${round}-${variant}-accounts"
cpuset=()
if [[ -n "${GLUONO_LAB_CPUSET:-}" ]]; then
    cpuset=(--cpuset-cpus "$GLUONO_LAB_CPUSET")
fi
failed=0

step() {
    echo
    echo "== $* ($SECONDS s)"
}

# Runs a bash script in the container as an account.
as() {
    local account="$1"
    shift
    docker exec -i -u "$account" -e "HOME=/home/$account" -w "/home/$account" \
        "$container" bash -s "$@"
}

check() {
    if [[ "$2" == "$3" ]]; then
        echo "PASS $1"
    else
        echo "FAIL $1: expected [$3], got [$2]"
        failed=1
    fi
}

# Waits up to 30 seconds for an account's service log to hold a count of
# lines with a text.
wait_for_log() {
    as "$1" "$2" "${3:-1}" <<'SCRIPT'
log="$HOME/.local/state/gluono/service.log"
for _ in $(seq 1 60); do
    [ "$(grep -c -F -- "$1" "$log" 2>/dev/null)" = "$2" ] && exit 0
    sleep 0.5
done
echo "not $2 lines with [$1] in $log" >&2
cat "$log" >&2 2>/dev/null || true
exit 1
SCRIPT
}

# Stops an account's service and waits up to 30 seconds for its end.
stop_service() {
    as "$1" <<'SCRIPT'
pkill -u "$(id -u)" -x gluono
for _ in $(seq 1 60); do
    pgrep -u "$(id -u)" -x gluono > /dev/null || exit 0
    sleep 0.5
done
exit 1
SCRIPT
}

# Starts an account's service as `gluono serve` in the background.
start_service() {
    docker exec -d -u "$1" -e "HOME=/home/$1" -w "/home/$1" "$container" \
        sh -c "exec gluono serve >> /tmp/$1.out 2>&1"
}

finish() {
    docker rm -f "$container" >/dev/null 2>&1 || true
}

step "build the program"
(cd "$CHECKOUT" && cargo build -q -p gluono --release)
program="${CARGO_TARGET_DIR:-$CHECKOUT/target}/release/gluono"

step "the machine"
if ! docker image inspect "$image" >/dev/null 2>&1; then
    docker build -q "${cpuset[@]}" -f "$HERE/machine.Dockerfile" --build-arg "VARIANT=${variant}" \
        -t "$image" "$HERE" >/dev/null
fi
trap finish EXIT
finish
docker run -d --init "${cpuset[@]}" --name "$container" --label "gluono.lab=glu${round}" \
    -v "$HERE/client:/lab:ro" "$image" >/dev/null
docker exec -u root "$container" sh -c 'useradd -m -s /bin/bash second && mkdir -p /srv/git && chmod 1777 /srv/git'
for account in user second; do
    as "$account" <<'SCRIPT'
set -euo pipefail
git config --global user.name "Lab User"
git config --global user.email "user@lab.invalid"
git config --global init.defaultBranch main
git config --global url."file:///srv/git/".insteadOf https://github.com/lab/
sh /lab/configure_push.sh site > /dev/null
SCRIPT
done
as user <<<"git --version; git lfs version"

if [[ -n "$base" ]]; then
    step "the base program's install and uninstall as user"
    docker cp "$base" "$container:/usr/local/bin/gluono"
    as user <<<'gluono install --yes > /dev/null'
    wait_for_log user " start 127.0.0.1:23245 "
    as user <<'SCRIPT'
set -euo pipefail
cp ~/.config/gluono/gluono.gitconfig /tmp/base.gitconfig
gluono uninstall --yes > /dev/null
for _ in $(seq 1 60); do
    if ! pgrep -u user -x gluono > /dev/null; then
        rm -rf ~/.local/state/gluono
        exit 0
    fi
    sleep 0.5
done
echo "the base service did not stop" >&2
ps -ef >&2
exit 1
SCRIPT
fi

step "install, site token and storage, user then second"
docker cp "$program" "$container:/usr/local/bin/gluono"
for account in user second; do
    as "$account" <<'SCRIPT'
set -euo pipefail
gluono install --yes > /dev/null
sed -i 's/"sites": \[\]/"sites": [{ "host": "github.com", "account": "lab", "token": "lab-token" }]/' \
    ~/.config/gluono/secrets.json
mkdir -p ~/nas
gluono storage add --yes --kind directory --path ~/nas --name lab-nas > /dev/null
SCRIPT
    if [[ "$account" == user ]]; then
        wait_for_log user " start 127.0.0.1:23245 "
    else
        wait_for_log second " start 127.0.0.1:23247 "
    fi
done

step "the ports and the git files"
check "user's service on 23245" "$(as user <<<'gluono settings show | sed -n 2p')" \
    "Service: 127.0.0.1:23245 · Gluono $("$program" --version | cut -d' ' -f2)"
check "second's service on 23247" "$(as second <<<'gluono settings show | sed -n 2p')" \
    "Service: 127.0.0.1:23247 · Gluono $("$program" --version | cut -d' ' -f2)"
check "user's config.json records no port" \
    "$(as user <<<'grep -c service_port ~/.config/gluono/config.json || true')" "0"
check "second's config.json records 23247" \
    "$(as second <<<'grep -o "\"service_port\": [0-9]*" ~/.config/gluono/config.json')" \
    '"service_port": 23247'
check "user's git file has no rewrite" \
    "$(as user <<<'grep -c "insteadOf = http://" ~/.config/gluono/gluono.gitconfig || true')" "0"
check "second's git file rewrites 23245 to 23247" \
    "$(as second <<<'grep -A1 "^\[url \"http://127.0.0.1:23247/\"\]" ~/.config/gluono/gluono.gitconfig | tail -1')" \
    "$(printf '\tinsteadOf = http://127.0.0.1:23245/')"
check "second's helper serves 23247" \
    "$(as second <<<'git config --global --includes --get-all credential.http://127.0.0.1:23247.helper | tail -1')" \
    "/usr/local/bin/gluono credential"
if [[ -n "$base" ]]; then
    check "user's git file is the base program's, byte for byte" \
        "$(as user <<<'cmp -s /tmp/base.gitconfig ~/.config/gluono/gluono.gitconfig && echo same')" "same"
fi

for account in user second; do
    repo="acct-$account"
    step "$account: push $repo through the account's service"
    pushed="$(as "$account" "$repo" <<<'sh /lab/configure_push.sh run lab-nas "$1" 1 5 2>&1')" || failed=1
    grep -E '^(PASS|FAIL)' <<<"$pushed" || true
    if grep -q '^FAIL' <<<"$pushed"; then
        failed=1
    fi
    step "$account: gluono repo clone lab/$repo and the sha256 of each large file"
    result="$(as "$account" "$repo" <<'SCRIPT'
set -euo pipefail
rm -rf ~/again
mkdir -p ~/again
gluono repo clone "lab/$1" --into ~/again --yes > /dev/null
cd ~/again/"$1"
sha256sum -c --quiet SHA256SUMS && echo "$(wc -l < SHA256SUMS) files match"
SCRIPT
)" || true
    check "$account: the clone's large files match" "$result" "2 files match"
    check "$account: .lfsconfig names 23245" \
        "$(as "$account" "$repo" <<<'git -C ~/again/"$1" config -f .lfsconfig lfs.url')" \
        "http://127.0.0.1:23245/s/lab-nas/lab/$repo"
done

step "the logs"
for account in user second; do
    other=second
    [[ "$account" == second ]] && other=user
    counts="$(as "$account" "$account" "$other" <<'SCRIPT'
log="$HOME/.local/state/gluono/service.log"
key="$(grep -o '"machine_key": "[0-9a-f]*"' ~/.config/gluono/secrets.json | cut -d'"' -f4)"
own="$(grep -c "POST /s/lab-nas/lab/acct-$1/objects/batch 200" "$log")"
relayed="$(grep -c "PUT /s/lab-nas/lab/acct-$1/objects/" "$log")"
foreign="$(grep -c "acct-$2" "$log")"
secret="$(grep -c -F -e "$key" -e "Authorization" -e "lab-token" "$log")"
echo "$((own > 0)) $((relayed > 0)) $foreign $secret"
SCRIPT
)"
    check "$account's log: own batches, own relayed uploads, none of the other account, no secret" \
        "$counts" "1 1 0 0"
done
check "second's log names its move" \
    "$(as second <<<'grep -c "port 127.0.0.1:23245 is taken, moved to 127.0.0.1:23247" ~/.local/state/gluono/service.log')" "1"

step "restart: second keeps 23247, and keeps it with 23245 free"
stop_service second
start_service second
wait_for_log second " start 127.0.0.1:23247 " 2 && echo "PASS second's restart beside user's service takes 23247" \
    || { echo "FAIL second's restart beside user's service"; failed=1; }
stop_service user
stop_service second
start_service second
wait_for_log second " start 127.0.0.1:23247 " 3 && echo "PASS second keeps 23247 with 23245 free" \
    || { echo "FAIL second keeps 23247 with 23245 free"; failed=1; }
start_service user
wait_for_log user " start 127.0.0.1:23245 " 2 && echo "PASS user's restart takes 23245" \
    || { echo "FAIL user's restart takes 23245"; failed=1; }

step "second uninstalls: its service and its rewrite go, user's service runs on"
as second <<<'gluono uninstall --yes > /dev/null'
check "second's git file is gone" \
    "$(as second <<<'test -e ~/.config/gluono/gluono.gitconfig && echo present || echo gone')" "gone"
check "second's service stopped" \
    "$(as second <<<'pgrep -u second -x gluono > /dev/null && echo running || echo stopped')" "stopped"
check "user's service still runs" "$(as user <<<'gluono settings show | sed -n 2p')" \
    "Service: 127.0.0.1:23245 · Gluono $("$program" --version | cut -d' ' -f2)"

echo
echo "accounts_check: $([[ $failed == 0 ]] && echo passed || echo failed) in $SECONDS s"
exit "$failed"

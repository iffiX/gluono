#!/usr/bin/env bash
# What `gluono deinit` does to this account's running service on Linux: the
# request to quit, the time the service takes to end, and what a push that
# runs through the service at that moment is left with.
#
#   deinit_check.sh <NNN> <ubuntu2204-systemd|ubuntu2204-tar> <release directory>
#
# The tar is installed by the release's install.sh --yes as `user`, on a
# machine booted with systemd and a user manager, or on one with no service
# manager, where `gluono init` starts the service as a process of its own.
# The steps, in order:
#
#   idle      deinit with the service running and nothing to serve.
#   transfer  deinit while user pushes a large file through its service,
#             its loopback slowed by tc to 40 Mbit/s: once a push of 20 MB,
#             which ends within the service's 30 s for running requests,
#             once one of 300 MB, which does not. After each, init again,
#             the push again when it failed, and the clone checked.
#
# After each deinit it prints the deinit's exit and time, the service's
# process and its record service.pid, and the push's exit and error lines.
# A step fails when a service runs after the deinit, its record is left,
# or the clone does not match.
#
# The images are glu<NNN>-package:<system>, built as package_check.sh builds
# them, and glu<NNN>-tc, an Alpine with tc that shares the machine's network
# to slow its loopback. The container glu<NNN>-deinit-<system> is removed
# when the check ends. $GLUONO_LAB_CPUSET, when set, is the CPUs the
# images' build and the container run on.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
SERVICE_WAIT=30
LOOPBACK_RATE=40mbit
LOOPBACK_BURST=1mb
SHORT_PUSH_MB=20
LONG_PUSH_MB=300

usage() {
    sed -n '2,28p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

[[ $# -eq 3 && "$1" =~ ^[0-9]{3}$ && -f "$3/SHA256SUMS" ]] || usage
round="$1"
system="$2"
release="$(cd "$3" && pwd)"
case "$system" in
    ubuntu2204-systemd | ubuntu2204-tar) ;;
    *) usage ;;
esac
cpus=()
[[ -z "${GLUONO_LAB_CPUSET:-}" ]] || cpus=(--cpuset-cpus "$GLUONO_LAB_CPUSET")
container="glu${round}-deinit-$system"

build_image() {
    local tag="$1"
    shift
    if ! docker image inspect "$tag" >/dev/null 2>&1; then
        echo "building $tag" >&2
        docker build -q "${cpus[@]}" "$@" -t "$tag" "$HERE" >/dev/null
    fi
}

build_image "glu${round}-package:ubuntu2204-tar" -f "$HERE/package_machine.Dockerfile" \
    --build-arg BASE=ubuntu:22.04
if ! docker image inspect "glu${round}-tc" >/dev/null 2>&1; then
    printf 'FROM alpine:3.25\nRUN apk add --no-cache iproute2-tc\n' |
        docker build -q "${cpus[@]}" -t "glu${round}-tc" - >/dev/null
fi
mounts=(-v "$release:/release:ro" -v "$HERE/client:/lab:ro")
docker rm -f "$container" >/dev/null 2>&1 || true
trap 'docker rm -f "$container" >/dev/null 2>&1 || true' EXIT
session=()
if [[ "$system" == ubuntu2204-systemd ]]; then
    build_image "glu${round}-package:$system" -f "$HERE/machine_systemd.Dockerfile" \
        --build-arg "BASE=glu${round}-package:ubuntu2204-tar"
    docker run -d "${cpus[@]}" --name "$container" --label "gluono.lab=glu${round}" \
        --privileged --cgroupns=private --tmpfs /run --tmpfs /run/lock "${mounts[@]}" \
        "glu${round}-package:$system" >/dev/null
    session=(-e XDG_RUNTIME_DIR=/run/user/1000)
    deadline=$((SECONDS + 60))
    until docker exec -u user "${session[@]}" "$container" systemctl --user is-system-running \
        >/dev/null 2>&1; do
        ((SECONDS < deadline)) || { echo "no user manager after 60 s" >&2; exit 1; }
        sleep 2
    done
else
    docker run -d --init "${cpus[@]}" --name "$container" --label "gluono.lab=glu${round}" \
        "${mounts[@]}" "glu${round}-package:$system" >/dev/null
fi

as_root() {
    docker exec -u root "$container" "$@"
}

as_user() {
    docker exec -u user -w /home/user -e HOME=/home/user ${session[@]+"${session[@]}"} \
        -e PATH=/home/user/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
        "$container" "$@"
}

# Runs tc in the machine's network.
tc_of_machine() {
    docker run --rm "${cpus[@]}" --network "container:$container" --cap-add NET_ADMIN \
        "glu${round}-tc" tc "$@"
}

step() {
    echo
    echo "== $*"
}

# The ids of user's `gluono serve` processes.
service_pids() {
    as_root sh -c 'for proc in /proc/[0-9]*; do
        [ "$(stat -c %U "$proc" 2>/dev/null)" = user ] || continue
        tr "\0" " " < "$proc/cmdline" 2>/dev/null | grep -q "gluono serve" && echo "${proc#/proc/}"
    done; true'
}

wait_for_service() {
    local deadline=$((SECONDS + SERVICE_WAIT))
    until [[ -n "$(service_pids)" ]]; do
        ((SECONDS < deadline)) || { echo "the service does not run" >&2; exit 1; }
        sleep 1
    done
}

# Waits until a command run in the container prints something.
wait_for() {
    local deadline=$((SECONDS + $1))
    shift
    until [[ -n "$(as_root sh -c "$*" 2>/dev/null)" ]]; do
        ((SECONDS < deadline)) || return 1
        sleep 1
    done
}

# Runs deinit, prints its last lines, its exit and its time, and checks that
# no service and no record are left.
deinit_and_check() {
    echo "  service before: $(service_pids | tr '\n' ' ')record $(as_root cat /home/user/.local/state/gluono/service.pid 2>/dev/null || echo none)"
    local started code=0 output
    started=$(date +%s.%N)
    output="$(as_user gluono deinit --yes 2>&1 < /dev/null)" || code=$?
    echo "  deinit: exit $code after $(awk -v a="$started" -v b="$(date +%s.%N)" 'BEGIN { printf "%.2f", b - a }') s"
    tail -n 3 <<< "$output" | sed 's/^/  deinit: /'
    [[ "$code" == 0 ]] || { echo "the deinit failed" >&2; exit 1; }
    [[ -z "$(service_pids)" ]] || { echo "a service runs after the deinit: $(service_pids)" >&2; exit 1; }
    ! as_root test -e /home/user/.local/state/gluono/service.pid || { echo "service.pid is left" >&2; exit 1; }
    echo "  service after: none, record none"
}

echo "== $system: $(as_root sh -c '. /etc/os-release && echo "$PRETTY_NAME"')"
as_user sh -c 'GLUONO_ASSET_DIR=/release sh /release/install.sh --yes < /dev/null' | tail -n 2
wait_for_service
as_user gluono --version

step "idle: deinit with nothing to serve"
deinit_and_check
as_user gluono init --yes > /dev/null
wait_for_service

step "transfer: deinit while user pushes through its service"
as_user sh -c 'git config --global user.name "Lab User" && git config --global user.email user@lab.invalid &&
    git config --global init.defaultBranch main && mkdir -p /srv/git/nas &&
    gluono storage add --yes --kind directory --path /srv/git/nas --name lab-nas > /dev/null'
address="$(as_user gluono settings show | sed -n 's/^Service: \([^ ]*\) .*/\1/p')"
tc_of_machine qdisc add dev lo root tbf rate "$LOOPBACK_RATE" burst "$LOOPBACK_BURST" latency 400ms
for size in "$SHORT_PUSH_MB" "$LONG_PUSH_MB"; do
    echo "-- a push of $size MB"
    as_root rm -f /tmp/push.log /tmp/push.exit
    as_user sh -c "(started=\$(date +%s); /lab/push_repo.sh http://$address lab-nas r-$size $size > /tmp/push.log 2>&1;
        echo \"\$? \$((\$(date +%s) - started))\" > /tmp/push.exit) > /dev/null 2>&1 &"
    wait_for 120 "pgrep -u user -f 'lfs pre-push'" || { echo "the push of $size MB did not reach git-lfs" >&2; exit 1; }
    sleep 1
    deinit_and_check
    wait_for 600 cat /tmp/push.exit
    read -r code seconds < <(as_root cat /tmp/push.exit)
    echo "  push of $size MB: exit $code after $seconds s"
    as_root sh -c 'grep -Ei "error|refused|fail" /tmp/push.log | head -n 5; true' | sed 's/^/  push: /'
    as_user gluono init --yes > /dev/null
    wait_for_service
    if [[ "$code" != 0 ]]; then
        as_user sh -c "cd ~/work/r-$size && git push -u origin main 2>&1 | tail -n 2" | sed 's/^/  push again: /'
    fi
    as_user /lab/clone_check.sh "r-$size" | sed 's/^/  /'
done
tc_of_machine qdisc del dev lo root
echo
echo "== pass"

#!/usr/bin/env bash
# What an upgrade and a removal do to every account's running Gluono, on a
# Linux machine with systemd, a virtual display and two accounts, `user`
# and `second`: the programs asked to quit, the time each takes to quit,
# and what runs after it, as whom, from which file, shown or hidden.
#
#   upgrade_check.sh <NNN> <ubuntu2204-deb|fedora-rpm> <release directory> [<older release directory>]
#
# The steps, in order:
#
#   older      with an older release: its own install.sh, then the release's
#              install.sh over it, both windows shown and both services
#              running. Without one: the release's install.sh.
#   by hand    the package installed again by apt-get or dnf, nobody at the
#              screen: both services running, no window, no display.
#   windows    the release's install.sh again, user's window shown and
#              second's hidden, both services running.
#   transfer   the release's install.sh again while user pushes a large file
#              through its service, its loopback slowed by tc to 40 Mbit/s:
#              once a push that ends within the wait, once one that does not.
#              A push that failed is run again after the upgrade, and the
#              clone of each is checked.
#   removal    install.sh --uninstall with both windows and services running.
#
# After each step it prints each Gluono process: its id, its account, its
# arguments, whether it runs the installed file, its cgroup, and its window
# shown or hidden. A watcher prints the moment the step asks the programs to
# quit, the appearance of /run/gluono, and the end of each program that ran
# before, from the start of the step. A step fails when a program that ran
# does not run again after an upgrade, runs again after the removal, or its
# window is not as it was.
#
# The image is glu<NNN>-package:<system>-systemd, built as package_check.sh
# builds it, and the container glu<NNN>-upgrade-<system> is removed when the
# check ends. $GLUONO_LAB_CPUSET, when set, is the CPUs the image's build and
# the container run on.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
SERVICE_WAIT=30
WINDOW_WAIT=60
# How long a window that should stay hidden is watched for showing.
HIDDEN_WAIT=4
# The rate of the slowed loopback, its burst above the loopback's 64 KiB
# packets, and the sizes of the two pushes in MB.
LOOPBACK_RATE=40mbit
LOOPBACK_BURST=1mb
SHORT_PUSH_MB=20
LONG_PUSH_MB=150

usage() {
    sed -n '2,36p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

[[ ($# -eq 3 || ($# -eq 4 && -f "$4/SHA256SUMS")) && "$1" =~ ^[0-9]{3}$ && -f "$3/SHA256SUMS" ]] || usage
round="$1"
system="$2"
release="$(cd "$3" && pwd)"
older=""
[[ $# -eq 3 ]] || older="$(cd "$4" && pwd)"
case "$system" in
    ubuntu2204-deb) base=ubuntu:22.04 kind=deb ;;
    fedora-rpm) base=fedora:45 kind=rpm ;;
    *) usage ;;
esac
cpus=()
[[ -z "${GLUONO_LAB_CPUSET:-}" ]] || cpus=(--cpuset-cpus "$GLUONO_LAB_CPUSET")
container="glu${round}-upgrade-$system"

build_image() {
    local tag="$1"
    shift
    if ! docker image inspect "$tag" >/dev/null 2>&1; then
        echo "building $tag" >&2
        docker build -q "${cpus[@]}" "$@" -t "$tag" "$HERE" >/dev/null
    fi
}

build_image "glu${round}-package:$system" -f "$HERE/package_machine.Dockerfile" \
    --build-arg "BASE=$base" --build-arg DESKTOP=1
build_image "glu${round}-package:$system-systemd" -f "$HERE/machine_systemd.Dockerfile" \
    --build-arg "BASE=glu${round}-package:$system"
mounts=(-v "$release:/release:ro" -v "$HERE/client:/lab:ro")
[[ -z "$older" ]] || mounts+=(-v "$older:/older:ro")
docker rm -f "$container" >/dev/null 2>&1 || true
trap 'docker rm -f "$container" >/dev/null 2>&1 || true' EXIT
docker run -d "${cpus[@]}" --name "$container" --label "gluono.lab=glu${round}" \
    --privileged --cgroupns=private --tmpfs /run --tmpfs /run/lock "${mounts[@]}" \
    "glu${round}-package:$system-systemd" >/dev/null

PATH_OF_ACCOUNT=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

as_root() {
    docker exec "$container" "$@"
}

# Runs a command as an account, with its user manager and the display.
as_account() {
    local name="$1" uid
    shift
    uid="$(as_root id -u "$name")"
    docker exec -u "$name" -w "/home/$name" -e "HOME=/home/$name" -e "XDG_RUNTIME_DIR=/run/user/$uid" \
        -e DISPLAY=:99 -e XDG_CURRENT_DESKTOP=lab -e "PATH=$PATH_OF_ACCOUNT" "$container" "$@"
}

# The same with no display, as over ssh with nobody at the screen.
as_account_headless() {
    local name="$1" uid
    shift
    uid="$(as_root id -u "$name")"
    docker exec -u "$name" -w "/home/$name" -e "HOME=/home/$name" -e "XDG_RUNTIME_DIR=/run/user/$uid" \
        -e XDG_CURRENT_DESKTOP=lab -e "PATH=$PATH_OF_ACCOUNT" "$container" "$@"
}

step() {
    echo
    echo "== $*"
    started=$SECONDS
}

took() {
    echo "== took $((SECONDS - started)) s"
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

# The ids of an account's processes of a program.
pids_of() {
    as_root sh -c 'for proc in /proc/[0-9]*; do
        [ "$(stat -c %U "$proc" 2>/dev/null)" = "$1" ] || continue
        exe=$(readlink "$proc/exe" 2>/dev/null) || continue
        [ "$exe" = "$2" ] || [ "$exe" = "$2 (deleted)" ] || continue
        [ -z "$3" ] || tr "\0" " " < "$proc/cmdline" | grep -q " $3" || continue
        echo "${proc#/proc/}"
    done' sh "$1" "$2" "${3:-}"
}

window_pid() {
    pids_of "$1" /usr/bin/gluono_gui | head -n 1
}

service_pid() {
    pids_of "$1" /usr/bin/gluono serve | head -n 1
}

# Whether a process shows a window on the display: shown or hidden.
window_state() {
    as_root sh -c 'n=0; for id in $(DISPLAY=:99 xdotool search --all --pid "$1" --name "^Gluono\$" 2>/dev/null); do
        DISPLAY=:99 xwininfo -id "$id" | grep -q "Map State: IsViewable" && n=$((n + 1)); done
        if [ "$n" -gt 0 ]; then echo shown; else echo hidden; fi' sh "$1"
}

# Prints every Gluono process: id, account, whether it runs the installed
# file, window, cgroup and arguments.
show_programs() {
    local line pid
    while read -r line; do
        [[ -n "$line" ]] || continue
        pid="${line%% *}"
        if [[ "$line" == *gluono_gui* ]]; then
            echo "  $line window $(window_state "$pid")"
        else
            echo "  $line"
        fi
    done < <(as_root sh -c 'for proc in /proc/[0-9]*; do
        exe=$(readlink "$proc/exe" 2>/dev/null) || continue
        case "$exe" in /usr/bin/gluono | /usr/bin/gluono_gui | "/usr/bin/gluono (deleted)" | "/usr/bin/gluono_gui (deleted)") ;; *) continue ;; esac
        file=old
        [ "$(sha256sum < "$proc/exe")" = "$(sha256sum < "${exe% (deleted)}")" ] && file=installed
        group=$(sed -n "s/^0:://p" "$proc/cgroup")
        echo "${proc#/proc/} $(stat -c %U "$proc") $file $group $(tr "\0" " " < "$proc/cmdline")"
    done' | sort -n)
}

# The watcher of a step, run as root in the container: it prints the end
# of each Gluono process that runs at its start, and the appearance of
# /run/gluono, in seconds from its start.
WATCHER='start=$(date +%s.%N)
since() { awk -v now="$(date +%s.%N)" -v start="$start" "BEGIN { printf \"%.2f\", now - start }"; }
pids=""
for proc in /proc/[0-9]*; do
    exe=$(readlink "$proc/exe" 2>/dev/null) || continue
    case "$exe" in /usr/bin/gluono | /usr/bin/gluono_gui) pids="$pids ${proc#/proc/}:$(stat -c %U "$proc"):${exe##*/}" ;; esac
done
echo "watching$pids"
record=""
while :; do
    if [ -z "$record" ] && [ -d /run/gluono ]; then record=1; echo "/run/gluono appears at $(since) s"; fi
    left=""
    for entry in $pids; do
        if [ -d "/proc/${entry%%:*}" ]; then left="$left $entry"; else echo "$entry ends at $(since) s"; fi
    done
    pids=$left
    sleep 0.05
done'

start_watcher() {
    as_root sh -c 'rm -f /tmp/watch.log; nohup sh -c "$1" > /tmp/watch.log 2>&1 & echo $! > /tmp/watch.pid' sh "$WATCHER"
    sleep 0.5
}

stop_watcher() {
    sleep 1
    as_root sh -c 'kill "$(cat /tmp/watch.pid)"; cat /tmp/watch.log' | sed 's/^/  watch: /'
}

# Starts an account's window, shown, or hidden as an upgrade starts a
# window that was hidden.
start_window() {
    local name="$1" state="$2"
    if [[ "$state" == hidden ]]; then
        as_account "$name" sh -c 'mkdir -p "$HOME/.local/state/gluono" && : > "$HOME/.local/state/gluono/window_hidden"
            setsid /usr/bin/gluono_gui --return > /dev/null 2>&1 < /dev/null &'
    else
        as_account "$name" sh -c 'setsid /usr/bin/gluono_gui > /dev/null 2>&1 < /dev/null &'
    fi
    local deadline=$((SECONDS + WINDOW_WAIT)) pid
    until pid="$(window_pid "$name")" && [[ -n "$pid" && "$(window_state "$pid")" == "$state" ]]; do
        ((SECONDS < deadline)) || { echo "$name's window does not run $state" >&2; exit 1; }
        sleep 1
    done
    if [[ "$state" == hidden ]]; then
        deadline=$((SECONDS + HIDDEN_WAIT))
        while ((SECONDS < deadline)); do
            [[ "$(window_state "$pid")" == hidden ]] || { echo "$name's window shows" >&2; exit 1; }
            sleep 0.5
        done
    fi
}

# Checks after an upgrade that each account's service and window that ran
# run again as new processes of the installed file, the window as it was.
check_returned() {
    local name state pid
    for name in user second; do
        pid="$(service_pid_wait "$name")" || { echo "$name's service did not start again" >&2; exit 1; }
        [[ " ${before_pids[*]} " != *" $pid "* ]] || { echo "$name's service $pid ran before" >&2; exit 1; }
    done
    for name in "${!window_states[@]}"; do
        state="${window_states[$name]}"
        local deadline=$((SECONDS + WINDOW_WAIT))
        until pid="$(window_pid "$name")" && [[ -n "$pid" && " ${before_pids[*]} " != *" $pid "* ]]; do
            ((SECONDS < deadline)) || { echo "$name's window did not open again" >&2; exit 1; }
            sleep 1
        done
        until [[ "$(window_state "$pid")" == shown ]] || ((SECONDS >= deadline)); do sleep 1; done
        [[ "$(window_state "$pid")" == "$state" ]] || {
            echo "$name's window $pid is $(window_state "$pid"), and was $state" >&2
            exit 1
        }
    done
    for name in user second; do
        [[ -n "${window_states[$name]:-}" || -z "$(window_pid "$name")" ]] || {
            echo "$name's window opened, and did not run before" >&2
            exit 1
        }
    done
    [[ -z "$(as_root sh -c 'ls -A /run/gluono 2>/dev/null')" ]] || { echo "/run/gluono is left" >&2; exit 1; }
}

service_pid_wait() {
    local deadline=$((SECONDS + SERVICE_WAIT)) pid
    until pid="$(service_pid "$1")" && [[ -n "$pid" ]]; do
        ((SECONDS < deadline)) || return 1
        sleep 1
    done
    echo "$pid"
}

# Notes the processes before a step.
note_before() {
    before_pids=()
    local name
    for name in user second; do
        before_pids+=("$(service_pid "$name")" "$(window_pid "$name")")
    done
    echo "before:"
    show_programs
}

install_release() {
    as_account user sh -c 'GLUONO_ASSET_DIR=/release sh /release/install.sh < /dev/null'
}

echo "== $system: $(as_root sh -c '. /etc/os-release && echo "$PRETTY_NAME"')"
deadline=$((SECONDS + 60))
until as_account user systemctl --user is-system-running >/dev/null 2>&1; do
    ((SECONDS < deadline)) || { echo "no user manager after 60 s" >&2; exit 1; }
    sleep 2
done
as_root loginctl enable-linger second
until as_account second systemctl --user is-system-running >/dev/null 2>&1; do
    ((SECONDS < deadline)) || { echo "no user manager of second after 60 s" >&2; exit 1; }
    sleep 2
done
docker exec -d -u user "$container" Xvfb :99 -ac -screen 0 1280x1024x24

declare -A window_states=()
step "older: ${older:+the older release, then }the release over it, both windows shown"
if [[ -n "$older" ]]; then
    as_account user sh -c 'GLUONO_ASSET_DIR=/older sh /older/install.sh --yes < /dev/null' | tail -n 2
    as_account second /usr/bin/gluono init --yes > /dev/null
    service_pid_wait user > /dev/null && service_pid_wait second > /dev/null
    start_window user shown
    start_window second shown
    window_states=([user]=shown [second]=shown)
    note_before
    start_watcher
    install_release | tail -n 3
    stop_watcher
    check_returned
else
    as_account user sh -c 'GLUONO_ASSET_DIR=/release sh /release/install.sh --yes < /dev/null' | tail -n 2
    as_account second /usr/bin/gluono init --yes > /dev/null
fi
echo "after:"
show_programs
as_account user /usr/bin/gluono --version
took

manager="$([[ "$kind" == deb ]] && echo apt-get || echo dnf)"
step "by hand: the package through $manager, nobody at the screen, no window"
for name in user second; do
    pid="$(window_pid "$name")"
    [[ -z "$pid" ]] || as_root kill -TERM "$pid"
done
sleep 2
window_states=()
service_pid_wait user > /dev/null && service_pid_wait second > /dev/null
note_before
start_watcher
case "$kind" in
    deb) as_root sh -c 'DEBIAN_FRONTEND=noninteractive apt-get install -y --reinstall /release/gluono_*_linux_x86_64.deb' | tail -n 2 ;;
    rpm) as_root sh -c 'dnf reinstall -y /release/gluono_*_linux_x86_64.rpm' | tail -n 2 ;;
esac
stop_watcher
check_returned
echo "after:"
show_programs
took

step "windows: install.sh, user's window shown and second's hidden"
start_window user shown
start_window second hidden
window_states=([user]=shown [second]=hidden)
note_before
start_watcher
install_release | tail -n 3
stop_watcher
check_returned
echo "after:"
show_programs
took

step "transfer: install.sh while user pushes through its service"
as_account user sh -c 'git config --global user.name "Lab User" && git config --global user.email user@lab.invalid &&
    git config --global init.defaultBranch main && mkdir -p /srv/git/nas &&
    gluono storage add --yes --kind directory --path /srv/git/nas --name lab-nas > /dev/null'
address="$(as_account user gluono settings show | sed -n 's/^Service: \([^ ]*\) .*/\1/p')"
as_root tc qdisc add dev lo root tbf rate "$LOOPBACK_RATE" burst "$LOOPBACK_BURST" latency 400ms
window_states=([user]=shown [second]=hidden)
for size in "$SHORT_PUSH_MB" "$LONG_PUSH_MB"; do
    echo "-- a push of $size MB"
    note_before
    as_root rm -f /tmp/push.log /tmp/push.exit
    as_account user sh -c "(started=\$(date +%s); /lab/push_repo.sh http://$address lab-nas r-$size $size > /tmp/push.log 2>&1;
        echo \"\$? \$((\$(date +%s) - started))\" > /tmp/push.exit) > /dev/null 2>&1 &"
    wait_for 120 "pgrep -u user -f 'lfs pre-push'" || { echo "the push of $size MB did not reach git-lfs" >&2; exit 1; }
    start_watcher
    install_release | tail -n 3
    stop_watcher
    wait_for 600 cat /tmp/push.exit
    read -r code seconds < <(as_root cat /tmp/push.exit)
    echo "  push of $size MB: exit $code after $seconds s"
    as_root sh -c 'grep -Ei "error|refused|fail" /tmp/push.log | head -n 5' | sed 's/^/  push: /'
    check_returned
    if [[ "$code" != 0 ]]; then
        as_account user sh -c "cd ~/work/r-$size && git push -u origin main 2>&1 | tail -n 2"
    fi
    as_account user /lab/clone_check.sh "r-$size"
done
as_root tc qdisc del dev lo root
echo "after:"
show_programs
took

step "removal: install.sh --uninstall, both windows and services running"
note_before
start_watcher
as_account user sh -c 'GLUONO_ASSET_DIR=/release sh /release/install.sh --uninstall --yes < /dev/null' | tail -n 2
stop_watcher
deadline=$((SECONDS + 30))
until [[ -z "$(show_programs)" ]] || ((SECONDS >= deadline)); do sleep 1; done
left="$(show_programs)"
echo "after: ${left:-no Gluono process}"
[[ -z "$left" ]] || { echo "a Gluono program runs after the removal" >&2; exit 1; }
as_root sh -c 'ls -d /run/gluono /home/*/.local/state/gluono/window_hidden 2>/dev/null' &&
    { echo "the removal left a record of the return" >&2; exit 1; }
echo "records of the return: none"
took

#!/usr/bin/env bash
# install.sh on a machine of its own, for real, from a directory of a
# release's files: a package with a changed byte refused, an install, an
# upgrade over itself, an uninstall, and the files each one leaves.
#
#   install_check.sh <directory of the release's files> [--push-clone] [<install.sh option>...]
#
# The options, such as --headless, go to install.sh beside --yes. With
# --push-clone, the lab's client scripts at /lab push 1 MB and 20 MB through
# the installed gluono to a directory storage, and clone them back, before
# the upgrade. Each step prints its time. After each install the service
# answers, registered or started as a process of its own; after the
# uninstall nothing answers, and on Linux no `gluono serve` of the account
# runs. On macOS, and on Linux with $DISPLAY set, the window program beside
# gluono is started before the uninstall and runs no more after it. The
# check changes the machine's programs, its git configuration and its
# service manager, and runs on a CI runner or in a lab container alone.
set -euo pipefail

[[ $# -ge 1 && -f "$1/SHA256SUMS" ]] || { sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
release="$(cd "$1" && pwd)"
shift
push_clone=""
if [[ "${1:-}" == --push-clone ]]; then
    push_clone=1
    shift
fi
options=("$@")
SERVICE_WAIT=30
WINDOW_WAIT=10

step() {
    echo
    echo "== $*"
    started=$SECONDS
}

took() {
    echo "== took $((SECONDS - started)) s"
}

# Polls `gluono settings show` until a line matches, up to SERVICE_WAIT seconds.
wait_for_status() {
    local pattern="$1" deadline=$((SECONDS + SERVICE_WAIT))
    until "$program" settings show | grep -Eq "$pattern"; do
        if ((SECONDS >= deadline)); then
            echo "no status line matches '$pattern' after ${SERVICE_WAIT}s" >&2
            "$program" settings show >&2
            return 1
        fi
        sleep 2
    done
}

# The configuration root of this system, as files.md places it.
config_root() {
    if [[ "$(uname -s)" == Darwin ]]; then
        echo "$HOME/Library/Application Support/Gluono"
    else
        echo "${XDG_CONFIG_HOME:-$HOME/.config}/gluono"
    fi
}

# The sha256 of config.json and secrets.json.
kept_files() {
    (cd "$(config_root)" && shasum -a 256 config.json secrets.json 2>/dev/null ||
        sha256sum config.json secrets.json)
}

# The service's address, as `gluono settings show` prints it.
service_address() {
    "$program" settings show | sed -n 's/^Service: \([^ ]*\) .*/\1/p'
}

# The pids of this account's `gluono serve` processes, on Linux.
serve_pids() {
    local proc
    [[ -d /proc/self ]] || return 0
    for proc in /proc/[0-9]*; do
        [[ -O "$proc" ]] || continue
        tr '\0' ' ' < "$proc/cmdline" 2>/dev/null | grep -Eq '(^|/)gluono serve( |$)' || continue
        echo "${proc#/proc/}"
    done
}

# The window program of the installed gluono, or nothing when there is no
# display to start it on.
window_program() {
    if [[ "$(uname -s)" == Darwin ]]; then
        echo /Applications/Gluono.app/Contents/MacOS/gluono_gui
    elif [[ -n "${DISPLAY:-}" && -x "$(dirname "$program")/gluono_gui" ]]; then
        echo "$(dirname "$program")/gluono_gui"
    fi
}

# The pids of this account's processes of the window program, its file
# removed or not.
window_pids() {
    local proc exe
    if [[ -d /proc/self ]]; then
        for proc in /proc/[0-9]*; do
            [[ -O "$proc" ]] || continue
            exe="$(readlink "$proc/exe" 2>/dev/null)" || continue
            [[ "$exe" == "$window" || "$exe" == "$window (deleted)" ]] || continue
            echo "${proc#/proc/}"
        done
    else
        pgrep -U "$(id -u)" -f "^$window" || true
    fi
}

registered() {
    "$program" settings show | grep -E '^(Registration|Service):' || true
}

marker="$(mktemp)"
work="$(mktemp -d)"
trap 'rm -rf "$work" "$marker"' EXIT

step "refused: every package with one bit of its last byte flipped"
cp -R "$release" "$work/changed"
for package in "$work"/changed/gluono_*; do
    size=$(wc -c < "$package")
    byte=$(tail -c 1 "$package" | od -An -tu1 | tr -d ' ')
    # shellcheck disable=SC2059
    printf "\\$(printf '%03o' $((byte ^ 1)))" | dd of="$package" bs=1 seek=$((size - 1)) conv=notrunc 2>/dev/null
    if [[ "$(tail -c 1 "$package" | od -An -tu1 | tr -d ' ')" == "$byte" ]]; then
        echo "$package did not change" >&2
        exit 1
    fi
done
code=0
GLUONO_ASSET_DIR="$work/changed" sh "$release/install.sh" --yes ${options[@]+"${options[@]}"} > "$work/refused" 2>&1 || code=$?
cat "$work/refused"
echo "exit $code"
[[ "$code" != 0 ]] && grep -q 'does not match its line in SHA256SUMS' "$work/refused"
if command -v gluono >/dev/null 2>&1; then
    echo "a gluono is installed after the refusal: $(command -v gluono)" >&2
    exit 1
fi
took

step "install"
GLUONO_ASSET_DIR="$release" sh "$release/install.sh" --yes ${options[@]+"${options[@]}"} | tee "$work/install"
program="$(sed -n 's/^Installed //p' "$work/install" | tail -n 1)"
[[ -x "$program" ]] || { echo "no program at '$program'" >&2; exit 1; }
"$program" --version
took

step "status"
wait_for_status '^Service: .* Gluono '
"$program" settings show
echo "gluono serve processes of this account: $(serve_pids | wc -l)"
took

if [[ -n "$push_clone" ]]; then
    step "push and clone through the installed gluono"
    git config --global user.name "Lab User"
    git config --global user.email "user@lab.invalid"
    git config --global init.defaultBranch main
    mkdir -p /srv/git/nas
    "$program" storage add --yes --kind directory --path /srv/git/nas --name lab-nas
    /lab/push_repo.sh "http://$(service_address)" lab-nas r-package 1 20 2>&1 | grep -v '^To \|^ \* \|^branch' || true
    /lab/clone_check.sh r-package
    echo "objects in /srv/git/nas/lab/r-package: $(find /srv/git/nas/lab/r-package -type f | wc -l)"
    took
fi

step "upgrade over itself"
before="$(kept_files)"
GLUONO_ASSET_DIR="$release" sh "$release/install.sh" --yes ${options[@]+"${options[@]}"} > "$work/upgrade"
tail -n 3 "$work/upgrade"
wait_for_status '^Service: .* Gluono '
after="$(kept_files)"
echo "$after"
[[ "$before" == "$after" ]] || { echo "config.json or secrets.json changed" >&2; exit 1; }
registered
took

window="$(window_program)"
if [[ -n "$window" ]]; then
    step "the window, before the uninstall"
    # Started from a subshell, so that it is no child of the check.
    ( "$window" > "$work/window.log" 2>&1 & )
    deadline=$((SECONDS + WINDOW_WAIT))
    until [[ -n "$(window_pids)" ]] || ((SECONDS >= deadline)); do sleep 1; done
    sleep 3
    if [[ -z "$(window_pids)" ]]; then
        echo "the window does not run" >&2
        cat "$work/window.log" >&2
        exit 1
    fi
    echo "window processes: $(window_pids | tr '\n' ' ')"
    took
fi

step "uninstall"
address="$(service_address)"
GLUONO_ASSET_DIR="$release" sh "$release/install.sh" --uninstall --yes
if [[ -e "$program" ]]; then
    echo "$program is still there" >&2
    exit 1
fi
if command -v curl >/dev/null 2>&1 && curl -fsS -o /dev/null "http://$address/" 2>/dev/null; then
    echo "something still answers on $address" >&2
    exit 1
fi
left="$(serve_pids)"
if [[ -n "$left" ]]; then
    echo "gluono serve still runs: $left" >&2
    exit 1
fi
echo "gluono serve processes of this account: 0"
if [[ -n "$window" ]]; then
    left="$(window_pids)"
    if [[ -n "$left" ]]; then
        echo "the window still runs: $left" >&2
        exit 1
    fi
    echo "window processes of this account: 0"
fi
took

step "left behind: the files under HOME changed since the check started"
find "$HOME" -newer "$marker" \( -type f -o -type l \) 2>/dev/null |
    grep -Ev '/(\.cargo|\.rustup|\.npm|\.cache/(pip|node)|work|clones|runners?)/' | sort || true
echo "git: $(git --version 2>&1)"
echo "the global git configuration's include.path: $(git config --global --get-all include.path || echo none)"

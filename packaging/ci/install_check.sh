#!/usr/bin/env bash
# install.sh on a machine of its own, for real, from a directory of a
# release's files: a package with a changed byte refused, an install, an
# upgrade over itself without --yes and with no terminal, an uninstall, and
# the files each one leaves.
#
#   install_check.sh <directory of the release's files> [--older <directory>] [--other <directory>] [--second <account>] [--push-clone] [<install.sh option>...]
#
# With --older, a directory of an older release's files: its own install.sh
# installs it first, and the release's install.sh upgrades it with the
# window running. With --other, a directory of another build of the same
# version, with its SHA256SUMS: the release's install.sh installs that
# build, then the release's over it, and the installed gluono and
# gluono_gui must be the package's, byte for byte, and the service the new
# gluono. Before each upgrade the window runs; it must end before the new
# gluono_gui is in place. After the upgrade it runs again, as a new process
# started with --return, where the install starts an account's programs
# again: on macOS, and on Linux for an account whose systemd manager runs.
# Elsewhere none runs after the install. Before the upgrade of the release
# over the other build the window runs hidden, started as an upgrade
# starts it, and after it the window must be hidden; it is shown in every
# other upgrade. With --second, on Linux with the deb or the rpm, another
# account runs `gluono init` and its window, hidden, before each upgrade
# and the uninstall: both must end, and run again after an upgrade by the
# same rule. The options,
# such as --headless, go to install.sh beside --yes, and alone for the
# upgrade over itself. With --push-clone, the
# lab's client scripts at /lab push 1 MB and 20 MB through the installed
# gluono to a directory storage, and clone them back, before the upgrade.
# Each step prints its time. After each install the service
# answers, registered or started as a process of its own; after the
# uninstall nothing answers, and on Linux no `gluono serve` of the account
# runs. On macOS, and on Linux with $DISPLAY set, the window program beside
# gluono is started before the uninstall and runs no more after it. The
# release's gluono is checked for the Google client by client_check.sh,
# which reads $GLUONO_GOOGLE_CLIENT_REQUIRED. The
# check changes the machine's programs, its git configuration and its
# service manager, and runs on a CI runner or in a lab container alone.
set -euo pipefail
trap 'echo "install_check.sh: line $LINENO exited with $?" >&2' ERR

usage() {
    sed -n '2,36p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

[[ $# -ge 1 && -f "$1/SHA256SUMS" ]] || usage
release="$(cd "$1" && pwd)"
shift
older=""
if [[ "${1:-}" == --older ]]; then
    [[ $# -ge 2 && -f "$2/SHA256SUMS" ]] || usage
    older="$(cd "$2" && pwd)"
    shift 2
fi
other=""
if [[ "${1:-}" == --other ]]; then
    [[ $# -ge 2 && -f "$2/SHA256SUMS" ]] || usage
    other="$(cd "$2" && pwd)"
    shift 2
fi
second=""
if [[ "${1:-}" == --second ]]; then
    [[ $# -ge 2 ]] && id -u "$2" >/dev/null 2>&1 || usage
    second="$2"
    shift 2
fi
push_clone=""
if [[ "${1:-}" == --push-clone ]]; then
    push_clone=1
    shift
fi
options=("$@")
HERE="$(cd "$(dirname "$0")" && pwd)"
# Whether this account's window runs hidden before the next upgrade.
hide_window=""
SERVICE_WAIT=30
WINDOW_WAIT=10
# How long a window that should stay hidden is watched for showing.
HIDDEN_WAIT=4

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

# The state root of an account's home, as files.md places it.
state_root_of() {
    if [[ "$(uname -s)" == Darwin ]]; then
        echo "$1/Library/Logs/Gluono"
    else
        echo "$1/.local/state/gluono"
    fi
}

# Whether a process shows a window: "shown", "hidden", or "unknown" where
# nothing reads it. On macOS a window of the process on the screen, on
# Linux a viewable X window of the process.
window_state() {
    local pid="$1" id count=0
    if [[ "$(uname -s)" == Darwin ]]; then
        count="$(osascript -l JavaScript -e "ObjC.import('CoreGraphics'); ObjC.import('Foundation');
            ObjC.deepUnwrap(ObjC.castRefToObject(\$.CGWindowListCopyWindowInfo(1, 0)))
                .filter(w => w.kCGWindowOwnerPID == $pid && w.kCGWindowLayer == 0).length")" ||
            { echo unknown; return; }
    elif [[ -n "${DISPLAY:-}" ]] && command -v xdotool >/dev/null && command -v xwininfo >/dev/null; then
        for id in $(xdotool search --all --pid "$pid" --name '^Gluono$' 2>/dev/null); do
            [[ "$(xwininfo -id "$id")" != *"Map State: IsViewable"* ]] || count=$((count + 1))
        done
    else
        echo unknown
        return
    fi
    if ((count > 0)); then echo shown; else echo hidden; fi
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
    local proc pattern='(^|/)gluono serve( |$)'
    [[ -d /proc/self ]] || return 0
    for proc in /proc/[0-9]*; do
        [[ -O "$proc" ]] || continue
        [[ "$(tr '\0' ' ' < "$proc/cmdline" 2>/dev/null)" =~ $pattern ]] || continue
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

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$@" | cut -d ' ' -f 1
    else
        shasum -a 256 "$@" | cut -d ' ' -f 1
    fi
}

# The sha256 of one program inside a package, read from the package itself:
# gluono or gluono_gui of a deb, an rpm or a disk image, gluono of a tar.
package_program_sha() {
    local package="$1" name="$2"
    case "$package" in
        *.deb) dpkg-deb --fsys-tarfile "$package" | tar -xO --wildcards "*usr/bin/$name" | sha256_of ;;
        *.rpm) rpm -qp --dump "$package" 2>/dev/null | awk -v path="/usr/bin/$name" '$1 == path { print $4 }' ;;
        *.tar.gz) tar -xzOf "$package" "$name" | sha256_of ;;
        *.dmg)
            mkdir -p "$work/dmg"
            hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$work/dmg" "$package" >/dev/null
            sha256_of "$work/dmg/Gluono.app/Contents/MacOS/$name"
            hdiutil detach "$work/dmg" >/dev/null
            ;;
    esac
}

# The programs an install put in place, one per line: gluono, and
# gluono_gui beside it when the package has one.
installed_programs() {
    echo "$program"
    if [[ "$(uname -s)" == Darwin ]]; then
        echo /Applications/Gluono.app/Contents/MacOS/gluono_gui
    elif [[ -x "$(dirname "$program")/gluono_gui" ]]; then
        echo "$(dirname "$program")/gluono_gui"
    fi
}

# Checks that each installed program is the one of the package that the
# install's output names, and prints the checksums.
check_programs_of() {
    local directory="$1" output="$2" name path installed packaged
    name="$(sed -n 's/^Installing \(gluono_[^ ]*\)$/\1/p' "$output" | tail -n 1)"
    [[ -f "$directory/$name" ]] || { echo "no package '$name' in $directory" >&2; return 1; }
    while read -r path; do
        installed="$(sha256_of "$path")"
        packaged="$(package_program_sha "$directory/$name" "$(basename "$path")")"
        echo "$path: installed ${installed:0:8}, in $name ${packaged:0:8}"
        [[ -n "$packaged" && "$installed" == "$packaged" ]] || {
            echo "$path is not the program of $directory/$name" >&2
            return 1
        }
    done < <(installed_programs)
}

# The pids of this account's service: its `gluono serve` processes on
# Linux, the service's process under launchd on macOS.
service_pids() {
    if [[ "$(uname -s)" == Darwin ]]; then
        launchctl print "gui/$(id -u)/com.gluono.service" 2>/dev/null | sed -n 's/^[[:space:]]*pid = \([0-9]*\)$/\1/p'
    else
        serve_pids
    fi
}

# Checks that the service runs and is no process of before, and on Linux
# that each `gluono serve` runs the installed gluono's file.
check_service_is_new() {
    local before="$1" pid now exe
    now="$(service_pids | xargs)"
    [[ -n "$now" ]] || { echo "the service does not run" >&2; return 1; }
    for pid in $now; do
        if [[ " $before " == *" $pid "* ]]; then
            echo "the service $pid ran before the install" >&2
            return 1
        fi
        if [[ -d /proc/self ]]; then
            exe="$(readlink "/proc/$pid/exe")"
            [[ "$exe" != *" (deleted)" && "$(sha256_of "/proc/$pid/exe")" == "$(sha256_of "$program")" ]] || {
                echo "the service $pid runs $exe, not the installed $program" >&2
                return 1
            }
        fi
    done
    echo "service processes: ${before:-none} before, $now after"
}

# Seconds since the epoch, with a fraction.
now_s() {
    local now
    now="$(date +%s.%N)"
    if [[ "$now" == *N ]]; then
        python3 -c 'import time; print(time.time())'
    else
        echo "$now"
    fi
}

# The moment a file's status last changed, in seconds with a fraction.
changed_s() {
    stat -c %.6Z "$1" 2>/dev/null || python3 -c 'import os, sys; print(os.stat(sys.argv[1]).st_ctime)' "$1"
}

# Writes the moment a process leaves the process table into a file.
watch_end() {
    local pid="$1" file="$2"
    while [[ -d "/proc/$pid" ]] || kill -0 "$pid" 2>/dev/null; do sleep 0.1; done
    now_s > "$file"
}

# The pids of an account's processes of a program, its file removed or not,
# on Linux; with an argument, only those whose command line also has it.
# Another account's program is read as root.
account_program_pids() {
    # shellcheck disable=SC2016
    sudo sh -c 'for proc in /proc/[0-9]*; do
        [ "$(stat -c %u "$proc" 2>/dev/null)" = "$1" ] || continue
        exe=$(readlink "$proc/exe" 2>/dev/null) || continue
        [ "$exe" = "$2" ] || [ "$exe" = "$2 (deleted)" ] || continue
        [ -z "$3" ] || tr "\0" " " < "$proc/cmdline" 2>/dev/null | grep -q " $3" || continue
        echo "${proc#/proc/}"
    done' sh "$1" "$2" "${3:-}"
}

# Runs a command as the second account, in its session when it has one.
as_second() {
    local runtime
    runtime="/run/user/$(id -u "$second")"
    sudo test -d "$runtime" || runtime=""
    sudo -u "$second" -H env ${runtime:+XDG_RUNTIME_DIR="$runtime"} \
        ${DISPLAY:+DISPLAY="$DISPLAY"} PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin "$@"
}

second_service_pids() {
    account_program_pids "$(id -u "$second")" "$program" serve
}

second_window_pids() {
    account_program_pids "$(id -u "$second")" "$window"
}

# Polls a command until it prints something, up to WINDOW_WAIT seconds.
wait_for_output() {
    local deadline=$((SECONDS + WINDOW_WAIT))
    until [[ -n "$("$@")" ]] || ((SECONDS >= deadline)); do sleep 0.5; done
    [[ -n "$("$@")" ]]
}

# Prints a window's state once it is shown, polling up to WINDOW_WAIT seconds
# when it should be shown and HIDDEN_WAIT seconds when it should stay hidden.
settled_window_state() {
    local pid="$1" expected="$2" state deadline
    deadline=$((SECONDS + $([[ "$expected" == shown ]] && echo "$WINDOW_WAIT" || echo "$HIDDEN_WAIT")))
    state="$(window_state "$pid")"
    until [[ "$state" != hidden ]] || ((SECONDS >= deadline)); do
        sleep 0.5
        state="$(window_state "$pid")"
    done
    echo "$state"
}

# Starts this account's window, and the second account's service and window
# where they apply, before an upgrade or the uninstall; a watcher writes the
# moment each window ends.
start_programs() {
    watchers=()
    if [[ -n "$window" ]]; then
        # A window is started again hidden, or shown when the last upgrade
        # left it hidden.
        if [[ -n "$(window_pids)" && (-n "$hide_window" ||
            "$(window_state "$(window_pids | head -n 1)")" == hidden) ]]; then
            for pid in $(window_pids); do kill -TERM "$pid"; done
            until [[ -z "$(window_pids)" ]]; do sleep 0.5; done
        fi
        if [[ -z "$(window_pids)" ]]; then
            local hidden=()
            if [[ -n "$hide_window" ]]; then
                mkdir -p "$(state_root_of "$HOME")"
                : > "$(state_root_of "$HOME")/window_hidden"
                hidden=(--return)
            fi
            # Started from a subshell, so that it is no child of the check.
            ( "$window" ${hidden[@]+"${hidden[@]}"} > "$work/window.log" 2>&1 & )
        fi
        wait_for_output window_pids || { echo "the window does not run" >&2; cat "$work/window.log" >&2; exit 1; }
        rm -f "$work/window_end"
        watch_end "$(window_pids | head -n 1)" "$work/window_end" &
        watchers+=("$!")
    fi
    if [[ -n "$second_applies" ]]; then
        if [[ -z "$(second_service_pids)" ]]; then
            as_second "$program" init --yes > "$work/second_install" 2>&1 || {
                echo "$second's gluono init exited with $?" >&2
                cat "$work/second_install" >&2
                exit 1
            }
        fi
        wait_for_output second_service_pids || { echo "$second's service does not run" >&2; cat "$work/second_install" >&2; exit 1; }
        if [[ -n "$window" ]]; then
            if [[ -z "$(second_window_pids)" ]]; then
                # Hidden, as an upgrade starts a window that was hidden.
                as_second sh -c 'mkdir -p "$1" && : > "$1/window_hidden" && "$0" --return > /dev/null 2>&1 &' \
                    "$window" "$(state_root_of "$(eval echo "~$second")")"
            fi
            wait_for_output second_window_pids || { echo "$second's window does not run" >&2; exit 1; }
            rm -f "$work/second_window_end"
            watch_end "$(second_window_pids | head -n 1)" "$work/second_window_end" &
            watchers+=("$!")
        fi
        echo "$second's service $(second_service_pids | xargs), window $(second_window_pids | xargs)"
    fi
    old_windows="$(window_pids | xargs)"
    if [[ -n "$window" ]]; then
        echo "window $old_windows, $(settled_window_state "$(window_pids | head -n 1)" \
            "$([[ -n "$hide_window" ]] && echo hidden || echo shown)")"
    fi
}

# Whether an upgrade starts an account's programs again: on macOS, and on
# Linux with the deb or the rpm when the account's systemd manager runs.
returns_for() {
    [[ "$(uname -s)" != Darwin ]] || return 0
    [[ "$program" == /usr/bin/gluono ]] && sudo test -S "/run/user/$1/systemd/private"
}

# The arguments of a process.
process_arguments() {
    if [[ -d /proc/self ]]; then
        sudo cat "/proc/$1/cmdline" 2>/dev/null | tr '\0' ' '
    else
        ps -o args= -p "$1"
    fi
}

# Checks after an upgrade that each program that ran before runs again as
# a new process where returns_for says so, and that none runs elsewhere: the
# window started with --return, the service of the installed program.
check_programs_returned() {
    local pid expected state
    if [[ -n "$window" ]]; then
        if returns_for "$(id -u)"; then
            wait_for_output window_pids || { echo "the window did not open again" >&2; exit 1; }
            pid="$(window_pids | head -n 1)"
            [[ " $old_windows " != *" $pid "* ]] || { echo "the window $pid ran before the install" >&2; exit 1; }
            [[ "$(process_arguments "$pid")" == *--return* ]] || {
                echo "the window $pid was not started with --return: $(process_arguments "$pid")" >&2
                exit 1
            }
            expected="$([[ -n "$hide_window" ]] && echo hidden || echo shown)"
            state="$(settled_window_state "$pid" "$expected")"
            echo "window: $old_windows before, $pid after, $(process_arguments "$pid"), $state"
            if [[ "$state" != "$expected" && "$state" != unknown ]]; then
                echo "the window $pid is $state, and was $expected" >&2
                exit 1
            fi
        else
            [[ -z "$(window_pids)" ]] || { echo "a window runs after the install: $(window_pids | xargs)" >&2; exit 1; }
            echo "window processes of this account: 0, as no systemd manager starts it again"
        fi
    fi
    if [[ -n "$second_applies" ]]; then
        if returns_for "$(id -u "$second")"; then
            wait_for_output second_service_pids || { echo "$second's service did not start again" >&2; exit 1; }
            [[ -z "$window" ]] || wait_for_output second_window_pids || {
                echo "$second's window did not open again" >&2
                exit 1
            }
            pid="$(second_window_pids | head -n 1)"
            state="$([[ -z "$pid" ]] || settled_window_state "$pid" hidden)"
            echo "$second's service $(second_service_pids | xargs), window $pid, $state"
            if [[ -n "$window" && "$state" == shown ]]; then
                echo "$second's window $pid is shown, and was hidden" >&2
                exit 1
            fi
        else
            [[ -z "$(second_window_pids)" ]] || { echo "$second's window runs: $(second_window_pids | xargs)" >&2; exit 1; }
            [[ -z "$(second_service_pids)" ]] || { echo "$second's service runs: $(second_service_pids | xargs)" >&2; exit 1; }
            echo "$second's service and window processes: 0, as no systemd manager starts them again"
        fi
    fi
}

# Checks after an upgrade or the uninstall that every window started before
# ended before the new gluono_gui was in place. After the uninstall, no
# window runs, and the second account's service ended and did not start
# again.
check_programs_ended() {
    local watcher deadline=$((SECONDS + WINDOW_WAIT)) end placed is_upgrade="${1:-}"
    for watcher in ${watchers[@]+"${watchers[@]}"}; do
        while kill -0 "$watcher" 2>/dev/null && ((SECONDS < deadline)); do sleep 0.5; done
        if kill -0 "$watcher" 2>/dev/null; then
            kill "$watcher" 2>/dev/null || true
            echo "a window still runs after the install" >&2
            exit 1
        fi
    done
    if [[ -n "$window" && -e "$window" ]]; then
        placed="$(changed_s "$window")"
        for end in "$work/window_end" "$work/second_window_end"; do
            [[ -f "$end" ]] || continue
            echo "$(basename "$end"): $(cat "$end"), the new gluono_gui in place at $placed"
            awk -v ended="$(cat "$end")" -v placed="$placed" 'BEGIN { exit !(ended < placed) }' || {
                echo "a window ended after the new gluono_gui was in place" >&2
                exit 1
            }
        done
    fi
    if [[ -n "$is_upgrade" ]]; then
        check_programs_returned
        return
    fi
    if [[ -n "$window" ]]; then
        [[ -z "$(window_pids)" ]] || { echo "a window runs after the install: $(window_pids | xargs)" >&2; exit 1; }
        echo "window processes of this account: 0"
    fi
    if [[ -n "$second_applies" ]]; then
        [[ -z "$(second_window_pids)" ]] || { echo "$second's window runs: $(second_window_pids | xargs)" >&2; exit 1; }
        [[ -z "$(second_service_pids)" ]] || { echo "$second's service runs: $(second_service_pids | xargs)" >&2; exit 1; }
        echo "$second's service and window processes: 0"
        if sudo test -S "/run/user/$(id -u "$second")/systemd/private"; then
            echo "$second's gluono.service: $(as_second systemctl --user is-active gluono.service || true)"
        fi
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

# The programs of an install, from its output.
read_programs() {
    program="$(sed -n 's/^Installed //p' "$1" | tail -n 1)"
    [[ -x "$program" ]] || { echo "no program at '$program'" >&2; exit 1; }
    "$program" --version
    window="$(window_program)"
    second_applies=""
    if [[ -n "$second" && -d /proc/self && "$program" == /usr/bin/gluono ]]; then
        second_applies=1
    fi
}

if [[ -n "$older" ]]; then
    step "install of the older release, with its own install.sh"
    GLUONO_ASSET_DIR="$older" sh "$older/install.sh" --yes ${options[@]+"${options[@]}"} | tee "$work/older"
    read_programs "$work/older"
    wait_for_status '^Service: .* Gluono '
    took
fi

first="${other:-$release}"
step "${older:+upgrade from the older release, the programs running: }install${other:+ of the other build}"
if [[ -n "$older" ]]; then
    old_service="$(service_pids | xargs)"
    start_programs
fi
GLUONO_ASSET_DIR="$first" sh "$release/install.sh" --yes ${options[@]+"${options[@]}"} | tee "$work/install"
read_programs "$work/install"
check_programs_of "$first" "$work/install"
if [[ -n "$older" ]]; then
    check_programs_ended upgrade
    wait_for_status '^Service: .* Gluono '
    check_service_is_new "$old_service"
fi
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

if [[ -n "$other" ]]; then
    step "the release's build over the other build of the same version, the window hidden"
    hide_window=1
    before="$(kept_files)"
    old_service="$(service_pids | xargs)"
    old_program="$(sha256_of "$program")"
    start_programs
    GLUONO_ASSET_DIR="$release" sh "$release/install.sh" --yes ${options[@]+"${options[@]}"} > "$work/other_upgrade"
    tail -n 3 "$work/other_upgrade"
    check_programs_ended upgrade
    check_programs_of "$release" "$work/other_upgrade"
    [[ "$(sha256_of "$program")" != "$old_program" ]] || {
        echo "the two builds have the same gluono: the step proves nothing" >&2
        exit 1
    }
    wait_for_status '^Service: .* Gluono '
    check_service_is_new "$old_service"
    [[ "$before" == "$(kept_files)" ]] || { echo "config.json or secrets.json changed" >&2; exit 1; }
    hide_window=""
    took
fi

step "upgrade over itself, without --yes and with no terminal"
before="$(kept_files)"
old_service="$(service_pids | xargs)"
start_programs
GLUONO_ASSET_DIR="$release" sh "$release/install.sh" ${options[@]+"${options[@]}"} < /dev/null > "$work/upgrade"
tail -n 3 "$work/upgrade"
check_programs_ended upgrade
check_programs_of "$release" "$work/upgrade"
wait_for_status '^Service: .* Gluono '
check_service_is_new "$old_service"
after="$(kept_files)"
echo "$after"
[[ "$before" == "$after" ]] || { echo "config.json or secrets.json changed" >&2; exit 1; }
registered
took

step "the Google client of the installed gluono"
"$HERE/client_check.sh" "$program"
took

if [[ -n "$window" || -n "$second_applies" ]]; then
    step "the programs that run before the uninstall"
    start_programs
    sleep 3
    [[ -z "$window" || -n "$(window_pids)" ]] || { echo "the window does not run" >&2; cat "$work/window.log" >&2; exit 1; }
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
check_programs_ended
took

step "left behind: the files under HOME changed since the check started"
find "$HOME" -newer "$marker" \( -type f -o -type l \) 2>/dev/null |
    grep -Ev '/(\.cargo|\.rustup|\.npm|\.cache/(pip|node)|work|clones|runners?)/' | sort || true
echo "git: $(git --version 2>&1)"
echo "the global git configuration's include.path: $(git config --global --get-all include.path || echo none)"

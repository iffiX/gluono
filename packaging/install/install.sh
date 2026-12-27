#!/bin/sh
# Installs Gluono on Linux or macOS, or removes it.
#
#   curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh
#   curl -fsSL https://github.com/iffiX/gluono/releases/latest/download/install.sh | sh -s -- --uninstall
#
# The script finds the system, the architecture and, on Linux, whether the
# machine has a desktop. It downloads SHA256SUMS and the one package that
# fits, refuses a package whose checksum differs, installs it, and runs
# `gluono init` with no terminal: it asks nothing and changes nothing,
# starts the service of an account that is set up, and prints the one line
# of an account that is not. With --yes it sets the account up.
#
#   Linux with a desktop, Debian or Ubuntu    the deb, through apt-get
#   Linux with a desktop, Fedora              the rpm, through dnf
#   Linux otherwise, or --headless            the tar: gluono alone, in ~/.local/bin
#   macOS                                     the disk image: Gluono.app in
#                                             /Applications, linked as
#                                             /usr/local/bin/gluono
#
# The deb, the rpm and macOS ask for the sudo password once, before anything
# is downloaded. An install over an older one upgrades it, and an install
# over another build of the same version replaces its files. Before the
# files change, every account's window and service of the installed Gluono
# are asked to quit, and what has not quit within 10 s is ended: by the
# deb's and the rpm's own scripts, by this script for the disk image, and
# by this script for this account's tar. After the install each service
# that ran runs again, and each window that ran opens again in its
# account's session, hidden when it was hidden.
#
# GLUONO_VERSION names a release, such as 0.1.0; the latest when unset.
# GLUONO_ASSET_DIR names a directory that holds SHA256SUMS and the packages;
# nothing is downloaded.
#
#   --headless    gluono alone, also on a Linux machine with a desktop
#   --yes         gluono init --yes, and passed on to gluono deinit
#   --uninstall   gluono deinit, then the package is removed, which asks
#                 every account's programs to quit
set -eu

RELEASES=https://github.com/iffiX/gluono/releases
OS_RELEASE=/etc/os-release
MACOS_APP=/Applications/Gluono.app
MACOS_LINK=/usr/local/bin/gluono
LINUX_PROGRAM=/usr/bin/gluono
LINUX_WINDOW=/usr/bin/gluono_gui
MACOS_WINDOW=$MACOS_APP/Contents/MacOS/gluono_gui
# The service's registration on each system, as gluono init writes it.
LINUX_SERVICE=gluono.service
MACOS_SERVICE=com.gluono.service
# The subcommand that removes this account's setup in a Gluono older than
# 0.1.1, which has no deinit.
OLD_DEINIT=uninstall
# How long the programs asked to quit have to quit, in seconds.
QUIT_WAIT_S=10
# How long apt-get waits for another program to release its lock, in seconds.
APT_LOCK_WAIT_S=300
# What apt prints in C when its package lists name no version of a
# dependency, or a version the archive no longer serves.
APT_STALE_LISTS_TEXT="unmet dependencies|not installable|has no installation candidate|Unable to locate package|Unable to fetch some archives"

fail() {
    echo "$1" >&2
    exit 1
}

# The architecture as the package names spell it.
machine_name() {
    case "$1" in
        x86_64 | amd64) echo x86_64 ;;
        aarch64 | arm64) echo aarch64 ;;
        *) return 1 ;;
    esac
}

# The desktop package of a Linux distribution: deb for Debian, Ubuntu and
# the systems built on them, rpm for Fedora. The RHEL family has no
# WebKitGTK 4.1, so it takes the tar.
linux_family() {
    [ -r "$OS_RELEASE" ] || return 1
    ids=$(
        # shellcheck disable=SC1090
        . "$OS_RELEASE"
        echo "${ID:-} ${ID_LIKE:-}"
    )
    for id in $ids; do
        case "$id" in
            debian | ubuntu) echo deb && return 0 ;;
        esac
    done
    id=$(
        # shellcheck disable=SC1090
        . "$OS_RELEASE"
        echo "${ID:-}"
    )
    [ "$id" != fedora ] || { echo rpm && return 0; }
    return 1
}

# The distribution's name, as os-release gives it.
linux_name() {
    if [ -r "$OS_RELEASE" ]; then
        (
            # shellcheck disable=SC1090
            . "$OS_RELEASE"
            echo "${PRETTY_NAME:-${ID:-Linux}}"
        )
    else
        echo Linux
    fi
}

# Whether the machine has a desktop: a graphical session runs, or a display
# manager can start one.
has_desktop() {
    [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}${XDG_CURRENT_DESKTOP:-}" ] && return 0
    for session in /usr/share/xsessions/*.desktop /usr/share/wayland-sessions/*.desktop; do
        [ -e "$session" ] && return 0
    done
    return 1
}

has_terminal() {
    (: </dev/tty) 2>/dev/null
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    else
        shasum -a 256 "$1" | cut -d ' ' -f 1
    fi
}

# Asks for the sudo password once, unless sudo runs a command without one,
# and keeps the ticket fresh while the script runs. Prints the keeper's pid;
# nothing when the script runs as root.
hold_root() {
    [ -n "$as_root" ] || return 0
    command -v sudo >/dev/null 2>&1 || fail "Run this as root, or install sudo first."
    if ! sudo -n true 2>/dev/null; then
        echo "Gluono asks for administrator rights once, to $1." >&2
        sudo -v </dev/tty >&2 || fail "sudo did not grant administrator rights; nothing was changed."
    fi
    (
        while sleep 30 && kill -0 "$2" 2>/dev/null; do
            sudo -n true 2>/dev/null || exit 0
        done
    ) </dev/null >/dev/null 2>&1 &
    echo "$!"
}

# Downloads one file of the release into the work directory.
fetch() {
    curl -fsSL --retry 3 -o "$work/$1" "$base/$1" || fail "Could not download $base/$1."
}

# Installs a deb with apt-get, its files again when the same version is
# installed. An install whose output names stale package lists runs apt-get
# update once, then the install again.
install_deb() {
    for attempt in first last; do
        {
            code=0
            $as_root env DEBIAN_FRONTEND=noninteractive LC_ALL=C apt-get install -y --reinstall \
                -o DPkg::Lock::Timeout="$APT_LOCK_WAIT_S" "$1" 2>&1 || code=$?
            echo "$code" >"$work/apt_exit"
        } | tee "$work/apt_out"
        code=$(cat "$work/apt_exit")
        [ "$code" != 0 ] || return 0
        if [ "$attempt" = last ] || ! grep -Eq "$APT_STALE_LISTS_TEXT" "$work/apt_out"; then
            return "$code"
        fi
        echo "Updating the package lists to find the package's dependencies"
        $as_root apt-get update -o DPkg::Lock::Timeout="$APT_LOCK_WAIT_S" || return
    done
}

# Installs an rpm with dnf, and reinstalls it when the same version is
# installed: `dnf install` of an installed version changes nothing.
install_rpm() {
    if rpm -q gluono >/dev/null 2>&1 \
        && [ "$(rpm -q --qf '%{EVR}' gluono)" = "$(rpm -qp --qf '%{EVR}' "$1" 2>/dev/null)" ]; then
        $as_root dnf reinstall -y "$1"
    else
        $as_root dnf install -y "$1"
    fi
}

# Marks packages as installed by the person, so that removing Gluono's
# package leaves them: `dnf mark user` of dnf 5, else `dnf mark install` of
# dnf 4.
mark_rpm_installed() {
    $as_root dnf -y mark user "$@" >/dev/null 2>&1 || $as_root dnf -y mark install "$@" >/dev/null
}

# Installs the tar's gluono into the account's ~/.local/bin.
install_tar() {
    mkdir -p "$work/tar" "$HOME/.local/bin"
    tar -xzf "$1" -C "$work/tar" gluono
    cp "$work/tar/gluono" "$HOME/.local/bin/.gluono.new"
    chmod 755 "$HOME/.local/bin/.gluono.new"
    mv -f "$HOME/.local/bin/.gluono.new" "$HOME/.local/bin/gluono"
}

# Copies Gluono.app from the disk image into /Applications and links its
# gluono into /usr/local/bin.
install_macos() {
    mount="$work/mount"
    mkdir -p "$mount"
    hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$mount" "$1" >/dev/null \
        || fail "hdiutil could not open $1; nothing was installed."
    code=0
    {
        $as_root rm -rf "$MACOS_APP" \
            && $as_root ditto "$mount/Gluono.app" "$MACOS_APP"
    } || code=$?
    hdiutil detach "$mount" >/dev/null || true
    [ "$code" = 0 ] || fail "Gluono.app could not be copied into /Applications."
    $as_root mkdir -p "$(dirname "$MACOS_LINK")"
    $as_root ln -sfn "$MACOS_APP/Contents/MacOS/gluono" "$MACOS_LINK"
}

# Whether the account's service manager has the service's registration.
service_is_registered() {
    case "$kind" in
        macos) launchctl print "gui/$(id -u)/$MACOS_SERVICE" >/dev/null 2>&1 ;;
        *) command -v systemctl >/dev/null 2>&1 \
            && systemctl --user cat "$LINUX_SERVICE" >/dev/null 2>&1 ;;
    esac
}

# Whether the service runs under the account's service manager.
service_is_running() {
    case "$kind" in
        macos) launchctl print "gui/$(id -u)/$MACOS_SERVICE" 2>/dev/null | grep -q 'state = running' ;;
        *) command -v systemctl >/dev/null 2>&1 \
            && systemctl --user is-active --quiet "$LINUX_SERVICE" 2>/dev/null ;;
    esac
}

# The ids of this account's processes that run a program, one per line.
# On Linux an argument, when one is named, is also on the command line.
account_pids() {
    if [ -d /proc/self ]; then
        for proc in /proc/[0-9]*; do
            [ -O "$proc" ] && [ "$(readlink "$proc/exe" 2>/dev/null)" = "$1" ] || continue
            [ -z "${2:-}" ] || tr '\000' ' ' < "$proc/cmdline" 2>/dev/null | grep -q " $2" || continue
            echo "${proc#/proc/}"
        done
    else
        ps -U "$(id -u)" -o pid= -o comm= | while read -r pid command; do
            if [ "$command" = "$1" ]; then echo "$pid"; fi
        done
    fi
}

# Waits until none of the processes runs, at most QUIT_WAIT_S seconds. The
# first argument is what runs kill: nothing, or sudo for another account's.
wait_for_end() {
    runner=$1
    shift
    tenths=0
    while [ "$tenths" -lt $((QUIT_WAIT_S * 10)) ]; do
        alive=""
        for pid in "$@"; do
            if $runner kill -0 "$pid" 2>/dev/null; then
                alive=1
                break
            fi
        done
        [ -n "$alive" ] || return 0
        sleep 0.1
        tenths=$((tenths + 1))
    done
}

# Asks this account's processes that account_pids finds to quit with
# SIGTERM, and ends with SIGKILL those that have not quit within QUIT_WAIT_S.
quit_processes() {
    pids=$(account_pids "$@")
    [ -n "$pids" ] || return 0
    for pid in $pids; do kill -TERM "$pid" 2>/dev/null || true; done
    # shellcheck disable=SC2086
    wait_for_end "" $pids
    for pid in $pids; do kill -KILL "$pid" 2>/dev/null || true; done
    # shellcheck disable=SC2086
    wait_for_end "" $pids
}

# The ids and accounts of every account's processes that run a program on
# macOS, one "<pid> <uid>" per line.
macos_pids() {
    ps -axo pid=,uid=,comm= | while read -r pid uid command; do
        if [ "$command" = "$1" ]; then echo "$pid $uid"; fi
    done
}

# Asks every account's gluono_gui and gluono of Gluono.app to quit, as
# root: SIGUSR2 to a window at an upgrade, which then records whether it
# was hidden, and SIGTERM otherwise. A program that has not quit within
# QUIT_WAIT_S is ended with SIGKILL. Each of those accounts' service is
# booted out of launchd, which would otherwise start the old program again.
# At an upgrade, return_windows and return_services name the accounts whose
# window and whose service under launchd ran. On Linux the deb's and the
# rpm's own scripts do the same.
quit_macos_programs() {
    window_signal=TERM
    [ "$1" != upgrade ] || window_signal=USR2
    windows=$(macos_pids "$MACOS_WINDOW")
    programs=$(macos_pids "$MACOS_APP/Contents/MacOS/gluono"; macos_pids "$MACOS_LINK")
    accounts=$(printf '%s\n%s\n' "$windows" "$programs" | awk 'NF == 2 { print $2 }' | sort -u)
    return_windows=""
    return_services=""
    if [ "$1" = upgrade ]; then
        return_windows=$(echo "$windows" | awk 'NF == 2 { print $2 }' | sort -u)
        for account in $accounts; do
            if $as_root launchctl print "gui/$account/$MACOS_SERVICE" 2>/dev/null | grep -q 'state = running'; then
                return_services="$return_services $account"
            fi
        done
    fi
    window_pids=$(echo "$windows" | awk 'NF == 2 { print $1 }')
    program_pids=$(echo "$programs" | awk 'NF == 2 { print $1 }')
    for pid in $window_pids; do $as_root kill -"$window_signal" "$pid" 2>/dev/null || true; done
    for pid in $program_pids; do $as_root kill -TERM "$pid" 2>/dev/null || true; done
    # shellcheck disable=SC2086
    wait_for_end "$as_root" $window_pids $program_pids
    for pid in $window_pids $program_pids; do $as_root kill -KILL "$pid" 2>/dev/null || true; done
    for account in $accounts; do
        $as_root launchctl bootout "gui/$account/$MACOS_SERVICE" 2>/dev/null || true
    done
}

# Starts again what quit_macos_programs named at an upgrade: each account's
# service, bootstrapped from its agent, and each window as
# `gluono_gui --return`, opened as that account in its session. An account
# with no session gets nothing, and its agent starts at its next log on.
return_macos_programs() {
    for account in $return_services; do
        name=$(id -un "$account" 2>/dev/null) || continue
        home=$(dscl . -read "/Users/$name" NFSHomeDirectory 2>/dev/null | awk '{ print $2 }')
        [ -n "$home" ] || continue
        $as_root launchctl bootstrap "gui/$account" "$home/Library/LaunchAgents/$MACOS_SERVICE.plist" \
            >/dev/null 2>&1 || true
    done
    for account in $return_windows; do
        name=$(id -un "$account" 2>/dev/null) || continue
        $as_root launchctl asuser "$account" sudo -u "$name" open -a "$MACOS_APP" --args --return \
            >/dev/null 2>&1 || true
    done
}

# Runs the deb's own preinst before apt-get, as dpkg runs it at an upgrade.
# A Gluono older than this script ends every program in its prerm, which
# dpkg runs before the new preinst could ask them to quit and record them.
quit_before_deb() {
    dpkg-deb --control "$1" "$work/control" 2>/dev/null && [ -f "$work/control/preinst" ] || return 0
    $as_root sh "$work/control/preinst" upgrade
}

# Starts this account's registered service: restarts the tar's, which runs
# on from the replaced file.
start_service() {
    case "$kind" in
        macos) launchctl kickstart "gui/$(id -u)/$MACOS_SERVICE" ;;
        tar) systemctl --user restart "$LINUX_SERVICE" ;;
        *) systemctl --user start "$LINUX_SERVICE" ;;
    esac
}

# The kinds of Gluono installed on this machine, one per line.
installed_kinds() {
    if [ "$system" = Darwin ]; then
        [ ! -d "$MACOS_APP" ] || echo macos
    else
        if command -v dpkg-query >/dev/null 2>&1 \
            && dpkg-query -W -f '${Status}' gluono 2>/dev/null | grep -q 'install ok installed'; then
            echo deb
        fi
        if command -v rpm >/dev/null 2>&1 && rpm -q gluono >/dev/null 2>&1; then
            echo rpm
        fi
    fi
    [ ! -x "$HOME/.local/bin/gluono" ] || echo tar
}

program_of() {
    case "$1" in
        macos) echo "$MACOS_LINK" ;;
        deb | rpm) echo "$LINUX_PROGRAM" ;;
        tar) echo "$HOME/.local/bin/gluono" ;;
    esac
}

window_of() {
    case "$1" in
        macos) echo "$MACOS_WINDOW" ;;
        deb | rpm) echo "$LINUX_WINDOW" ;;
    esac
}

# The subcommand of an installed gluono that removes this account's setup:
# deinit, or the older name when that gluono has no deinit.
deinit_of() {
    if "$1" deinit --help >/dev/null 2>&1; then echo deinit; else echo "$OLD_DEINIT"; fi
}

uninstall() {
    kinds=$(installed_kinds)
    [ -n "$kinds" ] || fail "Gluono is not installed here."
    first=$(echo "$kinds" | head -n 1)
    program=$(program_of "$first")
    if [ -z "$yes" ] && ! has_terminal; then
        fail "There is no terminal to answer the uninstall. Run the script again with --yes."
    fi
    deinit=$(deinit_of "$program")
    "$program" "$deinit" --dry-run
    for kind in $kinds; do
        case "$kind" in
            macos) echo "Remove $MACOS_APP and $MACOS_LINK" ;;
            deb | rpm) echo "Remove the package gluono" ;;
            tar) echo "Remove $HOME/.local/bin/gluono" ;;
        esac
    done
    if [ -z "$yes" ]; then
        printf 'Remove Gluono? [y/N] ' >/dev/tty
        read -r answer </dev/tty || answer=""
        case "$answer" in
            y | Y | yes | Yes) ;;
            *) fail "Nothing was changed." ;;
        esac
    fi
    keeper=""
    if echo "$kinds" | grep -qv '^tar$'; then
        keeper=$(hold_root "remove the package" "$$") || exit 1
    fi
    trap '[ -z "$keeper" ] || kill "$keeper" 2>/dev/null || true' EXIT
    code=0
    "$program" "$deinit" --yes </dev/null || code=$?
    [ "$code" = 0 ] || echo "gluono $deinit exited with $code; the package is removed all the same." >&2
    for kind in $kinds; do
        case "$kind" in
            macos)
                quit_macos_programs removal
                $as_root rm -rf "$MACOS_APP"
                if [ -L "$MACOS_LINK" ]; then
                    $as_root rm -f "$MACOS_LINK"
                fi
                ;;
            deb) $as_root env DEBIAN_FRONTEND=noninteractive apt-get remove -y gluono ;;
            rpm) $as_root dnf remove -y gluono ;;
            tar) rm -f "$HOME/.local/bin/gluono" ;;
        esac
    done
    echo "Gluono was removed. Its config.json and secrets.json stay on this machine."
}

main() {
    headless=""
    yes=""
    action=install
    for option in "$@"; do
        case "$option" in
            --headless) headless=1 ;;
            --yes) yes=1 ;;
            --uninstall) action=uninstall ;;
            *) fail "Unknown option $option. The options are --headless, --yes and --uninstall." ;;
        esac
    done
    if [ "$(id -u)" = 0 ]; then
        as_root=""
    else
        as_root=sudo
    fi

    system=$(uname -s)
    case "$system" in
        Darwin | Linux) ;;
        *) fail "Gluono has no package for $system." ;;
    esac
    if [ "$action" = uninstall ]; then
        kind=""
        uninstall
        return
    fi

    if [ "$system" = Darwin ]; then
        [ -z "$headless" ] || fail "Gluono has no headless package for macOS."
        kind=macos
        asset="gluono_[0-9][^_ ]*_macos_universal\\.dmg"
    else
        machine=$(machine_name "$(uname -m)") \
            || fail "Gluono has no package for Linux on $(uname -m)."
        kind=tar
        if [ -z "$headless" ] && has_desktop; then
            family=$(linux_family) || family=""
            if [ "$machine" != x86_64 ] || [ -z "$family" ]; then
                echo "Gluono has no desktop package for $(linux_name) on $machine; installing gluono alone."
            else
                kind=$family
            fi
        fi
        case "$kind" in
            tar) asset="gluono_[0-9][^_ ]*_linux_${machine}\\.tar\\.gz" ;;
            *) asset="gluono_[0-9][^_ ]*_linux_x86_64\\.$kind" ;;
        esac
    fi
    keeper=""
    if [ "$kind" != tar ]; then
        keeper=$(hold_root "install the package" "$$") || exit 1
    fi
    work=$(mktemp -d)
    trap 'rm -rf "$work"; [ -z "$keeper" ] || kill "$keeper" 2>/dev/null || true' EXIT
    if [ -n "${GLUONO_ASSET_DIR:-}" ]; then
        source_dir=$GLUONO_ASSET_DIR
        [ -f "$source_dir/SHA256SUMS" ] || fail "There is no SHA256SUMS in $source_dir."
    else
        if [ -n "${GLUONO_VERSION:-}" ]; then
            base="$RELEASES/download/v${GLUONO_VERSION#v}"
        else
            base="$RELEASES/latest/download"
        fi
        source_dir=$work
        fetch SHA256SUMS
    fi
    found=$(sed -n -E "s/^([0-9a-f]{64}) [ *]?($asset)\$/\\1 \\2/p" "$source_dir/SHA256SUMS" | head -n 1)
    [ -n "$found" ] || fail "The release has no package for this machine: no line of SHA256SUMS matches $asset."
    expected=${found%% *}
    name=${found#* }
    [ -n "${GLUONO_ASSET_DIR:-}" ] || fetch "$name"
    package="$source_dir/$name"
    [ -f "$package" ] || fail "There is no $name in $source_dir."
    [ "$(sha256_of "$package")" = "$expected" ] \
        || fail "$name does not match its line in SHA256SUMS; nothing was installed."
    case "$package" in
        /*) ;;
        *) package="$(pwd)/$package" ;;
    esac

    program=$(program_of "$kind")
    window=$(window_of "$kind")
    was_running=""
    had_service=""
    if service_is_running; then
        was_running=1
    elif [ -n "$(account_pids "$program" serve)" ] \
        && { [ -z "$window" ] || [ -z "$(account_pids "$window")" ]; }; then
        # A service with no service manager and no window to start it again.
        had_service=1
    fi
    case "$kind" in
        tar) [ -n "$was_running" ] || quit_processes "$program" serve ;;
        deb)
            if installed_kinds | grep -q '^deb$'; then
                quit_before_deb "$package"
            fi
            ;;
        macos) quit_macos_programs upgrade ;;
    esac
    echo "Installing $name"
    case "$kind" in
        deb)
            install_deb "$package"
            $as_root apt-mark manual git git-lfs >/dev/null
            ;;
        rpm)
            install_rpm "$package"
            mark_rpm_installed git git-lfs
            ;;
        tar) install_tar "$package" ;;
        macos) install_macos "$package" ;;
    esac
    echo "Installed $program"
    case "$kind" in
        tar)
            case ":$PATH:" in
                *":$HOME/.local/bin:"*) ;;
                *) echo "$HOME/.local/bin is not on PATH; run gluono as $program." ;;
            esac
            ;;
    esac

    if [ -n "$yes" ]; then
        "$program" init --yes </dev/null
    elif ! "$program" init </dev/null && service_is_registered; then
        was_running=1
    fi
    [ "$kind" != macos ] || return_macos_programs
    if [ -n "$was_running" ]; then
        start_service || fail "Gluono's service could not be started, and may still run the earlier program."
    fi
    if [ -n "$had_service" ] && [ -z "$(account_pids "$program" serve)" ]; then
        nohup "$program" serve </dev/null >/dev/null 2>&1 &
    fi
}

main "$@"

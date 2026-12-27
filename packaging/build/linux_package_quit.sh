#!/bin/sh
# Asks every account's Gluono programs to quit before the package's files
# change, and ends what has not quit within 10 s. It is the deb's preinst
# and prerm and the rpm's %pre and %preun, at an install, an upgrade and a
# removal, through install.sh, apt, dnf or a software centre alike. It runs
# as root, and no other account can send these signals.
#
# Each gluono that runs from /usr/bin gets SIGTERM. Each gluono_gui gets
# SIGTERM at a removal, and SIGUSR2 at an install or an upgrade: the window
# then records whether it was hidden. An install or an upgrade also records
# in /run/gluono what linux_package_return.sh starts again: each account
# whose gluono.service ran, and each account whose window ran, with the
# variables of that window's display. A removal deletes the record. Then
# each account's systemd manager stops gluono.service, which would
# otherwise start the old program again after an end with SIGKILL.
WINDOW=/usr/bin/gluono_gui
PROGRAM=/usr/bin/gluono
SERVICE=gluono.service
# The record of what an upgrade starts again, root's alone. The system
# empties /run at a restart.
RECORD=/run/gluono
# How long the programs have to quit, in tenths of a second.
QUIT_WAIT_TENTHS=100
# How long an ended process has to leave the process table, in seconds.
STOP_WAIT_S=10
# The variables of a window's environment that its return starts it with:
# the display, the session's bus, the roots and the language.
WINDOW_VARIABLES='DISPLAY|WAYLAND_DISPLAY|XAUTHORITY|DBUS_SESSION_BUS_ADDRESS|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE|XDG_CONFIG_HOME|XDG_STATE_HOME|XDG_CACHE_HOME|XDG_DATA_HOME|XDG_DATA_DIRS|LANG|LANGUAGE|LC_ALL|LC_MESSAGES'

# The ids of the processes of every account that run a program, its file
# replaced or not.
pids_of() {
    for proc in /proc/[0-9]*; do
        exe=$(readlink "$proc/exe" 2>/dev/null) || continue
        if [ "$exe" = "$1" ] || [ "$exe" = "$1 (deleted)" ]; then
            echo "${proc#/proc/}"
        fi
    done
}

# The user id of each account whose systemd manager runs.
managers() {
    for runtime in /run/user/[0-9]*; do
        [ -S "$runtime/systemd/private" ] && echo "${runtime#/run/user/}"
    done
}

# Ends the processes of a program with SIGKILL and waits for each to leave.
end_program() {
    for pid in $(pids_of "$1"); do
        kill -KILL "$pid" 2>/dev/null || continue
        waited=0
        while kill -0 "$pid" 2>/dev/null && [ "$waited" -lt "$STOP_WAIT_S" ]; do
            sleep 1
            waited=$((waited + 1))
        done
    done
}

# The deb's prerm remove and deconfigure, and the rpm's %preun of an erase.
case "${1:-}" in
    remove | deconfigure | 0) is_upgrade="" ;;
    *) is_upgrade=1 ;;
esac

windows=$(pids_of "$WINDOW")
programs=$(pids_of "$PROGRAM")
if [ -n "$is_upgrade" ]; then
    window_signal=USR2
    mkdir -p "$RECORD"
    chmod 700 "$RECORD"
    for pid in $windows; do
        account=$(stat -c %u "/proc/$pid" 2>/dev/null) || continue
        tr '\000' '\n' < "/proc/$pid/environ" 2>/dev/null |
            grep -E "^($WINDOW_VARIABLES)=" > "$RECORD/window_$account" || true
    done
    if command -v systemctl >/dev/null 2>&1; then
        for account in $(managers); do
            name=$(id -nu "$account" 2>/dev/null) || continue
            if systemctl --user -M "$name@" is-active --quiet "$SERVICE" 2>/dev/null; then
                : > "$RECORD/service_$account"
            fi
        done
    fi
else
    window_signal=TERM
    rm -rf "$RECORD"
fi

for pid in $windows; do
    kill -"$window_signal" "$pid" 2>/dev/null || true
done
for pid in $programs; do
    kill -TERM "$pid" 2>/dev/null || true
done
tenths=0
while [ "$tenths" -lt "$QUIT_WAIT_TENTHS" ]; do
    running=""
    for pid in $windows $programs; do
        [ -d "/proc/$pid" ] && running=1 && break
    done
    [ -n "$running" ] || break
    sleep 0.1
    tenths=$((tenths + 1))
done
if [ -n "$(pids_of "$WINDOW")$(pids_of "$PROGRAM")" ]; then
    echo "A Gluono program did not quit within $((QUIT_WAIT_TENTHS / 10)) s and is ended." >&2
fi
end_program "$WINDOW"
end_program "$PROGRAM"
if command -v systemctl >/dev/null 2>&1; then
    for account in $(managers); do
        name=$(id -nu "$account" 2>/dev/null) || continue
        systemctl --user -M "$name@" stop "$SERVICE" >/dev/null 2>&1 || true
    done
fi
# A service its manager started again before the stop.
end_program "$PROGRAM"
exit 0

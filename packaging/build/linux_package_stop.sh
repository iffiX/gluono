#!/bin/sh
# Ends every account's Gluono programs before the package's files change:
# the deb's preinst and prerm, the rpm's %pre and %preun, at an install, an
# upgrade and a removal, through install.sh, apt, dnf or a software centre
# alike. It runs as root. Each gluono_gui, then each gluono, that runs from
# /usr/bin is ended with SIGKILL, as the MSI ends the programs on Windows.
# Then each account's systemd manager stops gluono.service, so that it does
# not start the old program again: the service starts at the account's next
# log on, or from `gluono install`.
WINDOW=/usr/bin/gluono_gui
PROGRAM=/usr/bin/gluono
SERVICE=gluono.service
# How long an ended process has to leave the process table, in seconds.
STOP_WAIT_S=10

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

# Ends the processes of a program and waits for each to leave.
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

end_program "$WINDOW"
end_program "$PROGRAM"
if command -v systemctl >/dev/null 2>&1; then
    for runtime in /run/user/[0-9]*; do
        [ -S "$runtime/systemd/private" ] || continue
        account=$(id -nu "${runtime#/run/user/}" 2>/dev/null) || continue
        systemctl --user -M "$account@" stop "$SERVICE" >/dev/null 2>&1 || true
    done
fi
# A service its manager started again before the stop.
end_program "$PROGRAM"
exit 0

#!/bin/sh
# Starts again, after an install or an upgrade, what linux_package_quit.sh
# asked to quit and recorded in /run/gluono, then deletes the record. It is
# the deb's postinst and the rpm's %post, and runs as root.
#
# Each recorded account's gluono.service is started by that account's
# systemd manager, and each recorded window by the same manager as
# `gluono_gui --return`, with the variables of the display it ran on. The
# window then runs as that account, in its session, and starts hidden when
# it was hidden. An account with no systemd manager, which has no session
# of its own, gets nothing.
#
# During an rpm upgrade the old package's %preun runs after this %post, and
# a Gluono older than this script ends every program there. The return
# then waits for the end of the transaction in a unit of the system's
# manager.
RECORD=/run/gluono
WINDOW=/usr/bin/gluono_gui
SERVICE=gluono.service
# How long a deferred return waits for the end of the rpm transaction, in
# seconds.
TRANSACTION_WAIT_S=3600

# The number of gluono packages the rpm database lists.
rpm_packages() {
    if command -v rpm >/dev/null 2>&1 && rpm -q gluono >/dev/null 2>&1; then
        rpm -q gluono | wc -l
    else
        echo 0
    fi
}

# Starts each recorded service and window, and deletes the record.
return_programs() {
    for record in "$RECORD"/service_*; do
        [ -e "$record" ] || continue
        account=${record##*_}
        name=$(id -nu "$account" 2>/dev/null) || continue
        [ -S "/run/user/$account/systemd/private" ] || continue
        systemctl --user -M "$name@" start "$SERVICE" >/dev/null 2>&1 || true
    done
    for record in "$RECORD"/window_*; do
        [ -e "$record" ] || continue
        account=${record##*_}
        name=$(id -nu "$account" 2>/dev/null) || continue
        [ -S "/run/user/$account/systemd/private" ] || continue
        set --
        while IFS= read -r variable; do
            set -- "$@" -E "$variable"
        done < "$record"
        # The window outlives a service it starts, as an application's scope does.
        systemd-run --user -M "$name@" --collect --quiet -p KillMode=process \
            "$@" "$WINDOW" --return >/dev/null 2>&1 || true
    done
    rm -rf "$RECORD"
}

# The deb's postinst configure, the rpm's %post, and the deferred return.
case "${1:-}" in
    configure | deferred | [0-9]*) ;;
    *) exit 0 ;;
esac
[ -d "$RECORD" ] || exit 0
if [ "$1" = deferred ]; then
    waited=0
    while [ "$(rpm_packages)" -gt 1 ] && [ "$waited" -lt "$TRANSACTION_WAIT_S" ]; do
        sleep 1
        waited=$((waited + 1))
    done
elif [ "$(rpm_packages)" -gt 1 ] && command -v systemd-run >/dev/null 2>&1 \
    && [ -d /run/systemd/system ] && cp "$0" "$RECORD/return.sh" \
    && systemd-run --quiet --collect --no-block /bin/sh "$RECORD/return.sh" deferred \
        >/dev/null 2>&1; then
    exit 0
fi
command -v systemctl >/dev/null 2>&1 || { rm -rf "$RECORD"; exit 0; }
return_programs
exit 0

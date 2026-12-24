#!/usr/bin/env bash
# The service's registration on a CI runner, for real: `gluono install`
# registers the service, turns its start at login on and starts it, and
# `gluono uninstall` stops it and removes it.
#
#   service_check.sh <gluono program>
#
# It changes the runner's git configuration and service manager, and runs
# on a CI runner alone.
set -euo pipefail

[[ $# -eq 1 ]] || { sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
program="$1"

# Waits up to 30 s for `gluono settings show` to print a line that matches.
wait_for_line() {
    local pattern="$1" deadline=$((SECONDS + 30))
    until "$program" settings show | grep -Eq "$pattern"; do
        if ((SECONDS >= deadline)); then
            echo "no line matches '$pattern' after 30 s:" >&2
            "$program" settings show >&2
            return 1
        fi
        sleep 2
    done
}

echo "== install"
"$program" install --yes
"$program" settings show
wait_for_line '^Registration: .* starts at login$'
wait_for_line '^Service: .* Gluono '

echo "== uninstall"
"$program" uninstall --yes
"$program" settings show
wait_for_line '^Registration: none$'
wait_for_line '^Service: .* not listening$'
echo "== the service was registered, started, stopped and removed"

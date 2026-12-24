#!/usr/bin/env bash
# The service's registration on a CI runner, for real: `gluono install`
# registers the service, turns its start at login on and starts it, and the
# reader of its output sees the output's end while the service runs, and
# `gluono uninstall` stops it and removes it.
#
#   service_check.sh <gluono program>
#
# It changes the runner's git configuration and service manager, and runs
# on a CI runner alone.
set -euo pipefail

[[ $# -eq 1 ]] || { sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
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

echo "== install, its output read through a pipe to its end"
"$program" install --yes | cat &
reader=$!
deadline=$((SECONDS + 60))
while kill -0 "$reader" 2>/dev/null; do
    if ((SECONDS >= deadline)); then
        echo "the output of gluono install did not end within 60 s" >&2
        exit 1
    fi
    sleep 1
done
wait "$reader"
"$program" settings show
wait_for_line '^Registration: .* starts at login$'
wait_for_line '^Service: .* Gluono '

echo "== uninstall"
"$program" uninstall --yes
"$program" settings show
wait_for_line '^Registration: none$'
wait_for_line '^Service: .* not listening$'
echo "== the service was registered, started, stopped and removed"

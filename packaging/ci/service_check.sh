#!/usr/bin/env bash
# The service's registration on a CI runner, for real: `gluono init`
# registers the service, turns its start at login on and starts it, and the
# reader of its output sees the output's end while the service runs, and
# `gluono deinit` stops it and removes it, after which a command is refused.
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

echo "== init, its output read through a pipe to its end"
"$program" init --yes | cat &
reader=$!
deadline=$((SECONDS + 60))
while kill -0 "$reader" 2>/dev/null; do
    if ((SECONDS >= deadline)); then
        echo "the output of gluono init did not end within 60 s" >&2
        exit 1
    fi
    sleep 1
done
wait "$reader"
"$program" settings show
wait_for_line '^Registration: .* starts at login$'
wait_for_line '^Service: .* Gluono '

port="$("$program" settings show | sed -n -E 's/^Service: 127\.0\.0\.1:([0-9]+) .*/\1/p')"

echo "== deinit"
"$program" deinit --yes
refusal="$("$program" settings show 2>&1 < /dev/null)" && { echo "settings show ran on an account that is not set up" >&2; exit 1; }
[[ "$refusal" == "Git of this account does not use Gluono. Run gluono init." ]] \
    || { echo "settings show printed: $refusal" >&2; exit 1; }
"$program" init --dry-run | grep -Fx 'Git of this account does not use Gluono.'
deadline=$((SECONDS + 30))
while (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; do
    if ((SECONDS >= deadline)); then
        echo "the service still listens on $port after 30 s" >&2
        exit 1
    fi
    sleep 2
done
echo "== the service was registered, started, stopped and removed"

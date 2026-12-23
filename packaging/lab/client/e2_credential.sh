#!/bin/sh
# E2: does git-lfs take the machine key from the credential helper configured
# for the service's address, and which other helpers does git ask?
#
#   e2_credential.sh <service> <machine-key>
#   e2_credential.sh http://127.0.0.1:23245 12345678
#
# The service demands Basic authentication, user `gluono`. Each case below
# runs with its own global configuration (GIT_CONFIG_GLOBAL) and
# GIT_TERMINAL_PROMPT=0, so a prompt shows as a failure:
#
#   before    a generic `credential.helper` line written before Gluono's lines
#   after     the same line written after them
#   wrong     a wrong machine key, pushes capped at 60 seconds
#
# Two logging helpers stand beside the lab's helper: a generic one, and one
# for another host (http://127.0.0.1:47399). Each case prints its exit code
# and every helper call, counted by operation.
set -u
service="${1:?usage: e2_credential.sh <service> <machine-key>}"
key="${2:?usage: e2_credential.sh <service> <machine-key>}"
dir="$HOME/.lab/e2"
rm -rf "$dir"
mkdir -p "$dir"
export GIT_TERMINAL_PROMPT=0

generic_line() {
    git config --global --add credential.helper \
        "!f(){ echo \"generic \$1\" >> $dir/other.log; }; f"
}

other_host_line() {
    git config --global --add credential.http://127.0.0.1:47399.helper \
        "!f(){ echo \"other-host \$1\" >> $dir/other.log; }; f"
}

report() {
    echo "--- $1: exit $2"
    echo "lab helper:"
    sort "$HOME/.lab/credential.log" 2>/dev/null | uniq -c
    echo "other helpers:"
    sort "$dir/other.log" 2>/dev/null | uniq -c
}

reset_logs() {
    rm -f "$HOME/.lab/credential.log" "$dir/other.log"
}

umask 077
printf '%s' "$key" > "$HOME/.lab/machine_key"

for case in before after; do
    export GIT_CONFIG_GLOBAL="$dir/$case.gitconfig"
    : > "$GIT_CONFIG_GLOBAL"
    [ "$case" = before ] && generic_line
    /lab/configure_git.sh "$service"
    other_host_line
    [ "$case" = after ] && generic_line
    reset_logs
    timeout 120 /lab/push_repo.sh "$service" lab "e2-$case" 1 1 1 >"$dir/$case.push.out" 2>&1
    report "$case push" $?
    reset_logs
    timeout 120 /lab/clone_check.sh "e2-$case" >"$dir/$case.clone.out" 2>&1
    report "$case clone" $?
done

export GIT_CONFIG_GLOBAL="$dir/before.gitconfig"
printf '%s' "wrong-$key" > "$HOME/.lab/machine_key"
reset_logs
cd "$HOME/work/e2-before" || exit 1
head -c 1048576 /dev/urandom > wrong.bin
git add wrong.bin
git commit -q -m "Add a file pushed with a wrong key."
start=$(date +%s)
timeout 60 git push >"$dir/wrong.push.out" 2>&1
code=$?
echo "wrong push took $(($(date +%s) - start)) s"
report "wrong push" "$code"
echo "git-lfs said:"
grep -v '^ *$' "$dir/wrong.push.out" | head -n 8
printf '%s' "$key" > "$HOME/.lab/machine_key"

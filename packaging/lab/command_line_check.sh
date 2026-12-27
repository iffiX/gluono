#!/usr/bin/env bash
# The command line suite: the commands that put a repository on a storage,
# run on two lab machines with the real `gluono serve`, and a directory both
# machines mount as the storage.
#
#   command_line_check.sh <NNN> <old|new>     build, bring the lab up, run, take it down
#
# It builds the release program on this machine, starts the lab of round NNN
# and variant, copies the program into m1 and m2, and on each writes the
# site github.com of account lab, runs `gluono init --yes`, stores the
# site's token lab-token in secrets.json, runs
# `gluono storage add --yes` (the directory /srv/git/nas as lab-nas), and
# waits for the service the install started. git reaches https://github.com/lab/<repo>.git at
# file:///srv/git/<repo>.git through an `insteadOf` of the person's own. The
# cases, each printed under its own heading:
#
#   configure     configure_push.sh on m1 and clone_check.sh on m2
#   clone         on m1, `repo clone` of a repository whose large files were
#                 committed the old way, `repo folder` on its folder, and
#                 `repo lfs set --push` with the suggestion, then the usage
#                 `storage show` and `repo lfs show` print; on m2, `repo clone`
#                 and the sha256 of every large file, timed
#   no identity   on m1 with no user.name and no user.email: a new empty
#                 repository cloned and configured with --push; a repository
#                 with history from m2 configured with --push and cloned on m2
#                 with the same sha256; a refusing pre-commit hook that leaves
#                 the clone as before, then another pattern; a push to an
#                 unreachable remote, then a run with nothing to commit that
#                 pushes, by the command and by the service's configure_lfs
#   gitignore     on m1, a repository whose .gitignore names .gitattributes,
#                 .lfsconfig and *.data: both files committed and pushed, an
#                 ignored file of the person's left out
#   killed        on m1, a configure stopped by a signal in its commit's
#                 hook, then a configure of another pattern that puts back
#                 what the first left and commits; a kill of the whole group
#                 leaves git's index.lock, which the next configure names and
#                 removes before it restores; a lock with no stopped run is
#                 left, and git's words name it
#
# The lab is taken down when the suite ends, whether it passed or not.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"
NAS=/srv/git/nas
REPO=cli-flow

usage() {
    sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

step() {
    echo
    echo "== $*"
}

[[ $# -eq 2 && "$1" =~ ^[0-9]{3}$ && ( "$2" == old || "$2" == new ) ]] || usage
round="$1"
variant="$2"
p="glu${round}-${variant}"
m1="$p-m1"
m2="$p-m2"

# Runs a bash script on a machine as its user.
on() {
    local machine="$1"
    shift
    docker exec -i "$@" "$machine" bash -s
}

# Waits up to 30 seconds for the start line of the service the install
# started on a machine, in its log.
wait_for_service() {
    on "$1" <<'SCRIPT'
for _ in $(seq 1 60); do
    grep -q ' start 127.0.0.1:23245' /home/user/.local/state/gluono/service.log 2>/dev/null && exit 0
    sleep 0.5
done
echo "the service did not start" >&2
cat /home/user/.local/state/gluono/service.log >&2
exit 1
SCRIPT
}

finish() {
    "$HERE/lab.sh" down "$round" "$variant" >/dev/null 2>&1 || true
}

step "build the release program"
(cd "$CHECKOUT" && cargo build -q -p gluono --release)
program="${CARGO_TARGET_DIR:-$CHECKOUT/target}/release/gluono"

step "lab up"
trap finish EXIT
"$HERE/lab.sh" up "$round" "$variant"

step "site, install, storage and service on m1 and m2"
for machine in "$m1" "$m2"; do
    docker cp "$program" "$machine:/usr/local/bin/gluono"
    on "$machine" <<SCRIPT
set -euo pipefail
git config --global user.name "Lab User"
git config --global user.email "user@lab.invalid"
git config --global init.defaultBranch main
git config --global url."file:///srv/git/".insteadOf https://github.com/lab/
sh /lab/configure_push.sh site > /dev/null
gluono init --yes > /dev/null
sed -i 's/"sites": \[\]/"sites": [{ "host": "github.com", "account": "lab", "token": "lab-token" }]/' \
    ~/.config/gluono/secrets.json
mkdir -p $NAS
gluono storage add --yes --kind directory --path $NAS --name lab-nas
SCRIPT
    wait_for_service "$machine"
done
on "$m1" <<<"git --version; git lfs version; gluono --version"

step "configure: configure_push.sh run lab-nas cli-configure 1 5 on m1"
on "$m1" <<'SCRIPT'
sh /lab/configure_push.sh run lab-nas cli-configure 1 5 2>&1 | grep -v '^To \|^ \* \|^branch\|Uploading\|^$'
SCRIPT
step "configure: clone_check.sh cli-configure on m2"
on "$m2" <<<"sh /lab/clone_check.sh cli-configure"

step "clone: a repository with large files committed the old way"
on "$m1" <<SCRIPT
set -euo pipefail
seed="\$(mktemp -d)"
rm -rf /srv/git/$REPO.git
git init -q --bare /srv/git/$REPO.git
cd "\$seed"
git init -q
head -c 12582912 /dev/urandom > model.bin
head -c 3145728 /dev/urandom > texture.psd
echo notes > notes.txt
sha256sum model.bin texture.psd > SHA256SUMS
git add -A
git commit -q -m "Add large files before LFS."
git push -q https://github.com/lab/$REPO.git main
rm -rf "\$seed"
SCRIPT

step "clone: repo clone, repo folder and repo lfs set --push on m1"
on "$m1" <<SCRIPT
set -euo pipefail
mkdir -p ~/work
started="\$(date +%s)"
gluono repo clone lab/$REPO --into ~/work --yes
gluono repo folder lab/$REPO ~/work/$REPO --yes
cd ~/work/$REPO
gluono repo lfs set --storage lab-nas --push --yes
echo "m1 took \$(( \$(date +%s) - started )) s"
failed=0
check() {
    if [ "\$2" = "\$3" ]; then echo "PASS \$1"; else echo "FAIL \$1: expected [\$3], got [\$2]"; failed=1; fi
}
check "first commit" "\$(git show --name-only --format= HEAD~1 | sort | tr '\n' ' ')" ".gitattributes .lfsconfig "
check "second commit" "\$(git show --name-only --format= HEAD | sort | tr '\n' ' ')" "model.bin "
check "pushed" "\$(git --git-dir=/srv/git/$REPO.git rev-parse main)" "\$(git rev-parse HEAD)"
check "recorded folder" "\$(grep -c '\"folder\": \"/home/user/work/$REPO\"' ~/.config/gluono/config.json)" "1"
check "objects in the storage" "\$(find $NAS/lab/$REPO -type f | wc -l)" "1"
shown="\$(gluono storage show lab-nas)"
check "storage show objects" "\$(echo "\$shown" | grep '^Objects:')" "Objects: \$(find $NAS -type f | wc -l)"
usage="\$(echo "\$shown" | awk -v r="Repository: lab/$REPO" '\$0 == r { on = 1; next } on && \$0 == "" { on = 0 } on' | grep -E '^(In use|Obsolete|Trash):' | tr '\n' ' ')"
check "storage show usage" "\$usage" "In use: 12 MB Obsolete: 0 Trash: 0 "
check "lfs show usage" "\$(gluono repo lfs show | grep -E '^(In use|Obsolete|Trash):' | tr '\n' ' ')" "In use: 12 MB Obsolete: 0 Trash: 0 "
exit "\$failed"
SCRIPT

step "clone: repo clone on m2 and the sha256 of each large file"
on "$m2" <<SCRIPT
set -euo pipefail
mkdir -p ~/work
started="\$(date +%s)"
gluono repo clone lab/$REPO --into ~/work --yes
echo "m2 took \$(( \$(date +%s) - started )) s"
cd ~/work/$REPO
sha256sum -c SHA256SUMS
if head -c 23 model.bin | grep -q 'version https://git-lfs'; then
    echo "FAIL a pointer was left in the working tree"
    exit 1
fi
echo "PASS clone on m2"
SCRIPT

step "service logs: batch requests"
for machine in "$m1" "$m2"; do
    echo "$machine: $(on "$machine" <<<"grep -c batch /home/user/.local/state/gluono/service.log || true")"
done

step "no identity: m1 has no user.name and no user.email"
on "$m1" <<'SCRIPT'
git config --global --unset user.name
git config --global --unset user.email
if git -c user.useConfigOnly=true var GIT_AUTHOR_IDENT >/dev/null 2>&1; then
    echo "FAIL m1 still has an identity"
    exit 1
fi
echo "PASS m1 has no identity"
SCRIPT

step "no identity: a new empty repository, repo clone and repo lfs set --push on m1"
on "$m1" <<'SCRIPT'
set -euo pipefail
git init -q --bare /srv/git/empty-flow.git
cd ~/work
gluono repo clone lab/empty-flow --into ~/work --yes
cd empty-flow
gluono repo lfs set --storage lab-nas --track '*.data' --push --yes
failed=0
check() {
    if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: expected [$3], got [$2]"; failed=1; fi
}
gluono_identity="Gluono <gluono@noreply.invalid>|Gluono <gluono@noreply.invalid>"
check "commit's identity" "$(git log -1 --format='%an <%ae>|%cn <%ce>')" "$gluono_identity"
check "commit's files" "$(git show --name-only --format= HEAD | sort | tr '\n' ' ')" ".gitattributes .lfsconfig "
check "pushed" "$(git --git-dir=/srv/git/empty-flow.git rev-parse main)" "$(git rev-parse HEAD)"
check "upstream" "$(git rev-parse --abbrev-ref 'main@{upstream}')" "origin/main"
check "no identity written" "$(git config --get-regexp '^user\.' || true)" ""
exit "$failed"
SCRIPT

step "no identity: a repository with history from m2, configured with --push on m1"
on "$m2" <<'SCRIPT'
set -euo pipefail
seed="$(mktemp -d)"
git init -q --bare /srv/git/history-flow.git
cd "$seed"
git init -q
head -c 12582912 /dev/urandom > scan.data
head -c 3145728 /dev/urandom > notes.data
echo readme > README.txt
sha256sum scan.data notes.data > SHA256SUMS
git add -A
git commit -q -m "Add data files before LFS."
git push -q https://github.com/lab/history-flow.git main
rm -rf "$seed"
SCRIPT
on "$m1" <<'SCRIPT'
set -euo pipefail
started="$(date +%s)"
gluono repo clone lab/history-flow --into ~/work --yes
cd ~/work/history-flow
gluono repo lfs set --storage lab-nas --track '*.data' --push --yes
echo "m1 took $(( $(date +%s) - started )) s"
failed=0
check() {
    if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: expected [$3], got [$2]"; failed=1; fi
}
gluono_identity="Gluono <gluono@noreply.invalid>|Gluono <gluono@noreply.invalid>"
check "both commits' identity" "$(git log -2 --format='%an <%ae>|%cn <%ce>' | sort -u)" "$gluono_identity"
check "second commit" "$(git show --name-only --format= HEAD | sort | tr '\n' ' ')" "notes.data scan.data "
check "pushed" "$(git --git-dir=/srv/git/history-flow.git rev-parse main)" "$(git rev-parse HEAD)"
check "objects in the storage" "$(find /srv/git/nas/lab/history-flow -type f | wc -l)" "2"
exit "$failed"
SCRIPT
on "$m2" <<'SCRIPT'
set -euo pipefail
gluono repo clone lab/history-flow --into ~/work --yes
cd ~/work/history-flow
sha256sum -c SHA256SUMS
if head -c 23 scan.data | grep -q 'version https://git-lfs'; then
    echo "FAIL a pointer was left in the working tree"
    exit 1
fi
echo "PASS clone on m2"
SCRIPT

step "no identity: a refusing hook, then another pattern, on m1"
on "$m1" <<'SCRIPT'
set -euo pipefail
cd ~/work/empty-flow
echo staged > staged.txt
git add staged.txt
echo untracked > draft.txt
printf '#!/bin/sh\necho "hook: no" >&2\nexit 1\n' > .git/hooks/pre-commit
chmod +x .git/hooks/pre-commit
snapshot() {
    git rev-parse HEAD
    git ls-files --stage
    git status --porcelain=v1
    find . -path ./.git -prune -o -type f -print | sort | xargs sha256sum
    sha256sum .git/info/attributes 2>/dev/null || echo "no info/attributes"
}
before="$(snapshot)"
if gluono repo lfs set --track '*.bin' --push --yes > /tmp/hook.txt 2>&1; then
    echo "FAIL the run passed the hook"
    exit 1
fi
grep -q 'hook: no' /tmp/hook.txt && echo "PASS the hook's words" || { echo "FAIL the hook's words"; cat /tmp/hook.txt; exit 1; }
if [ "$(snapshot)" = "$before" ]; then echo "PASS the clone is as before"; else
    echo "FAIL the clone changed"; diff <(echo "$before") <(snapshot); exit 1; fi
rm .git/hooks/pre-commit
gluono repo lfs set --track '*.psd' --push --yes > /dev/null
test "$(git show HEAD:.gitattributes | tr '\n' ' ')" = "*.data filter=lfs diff=lfs merge=lfs -text *.psd filter=lfs diff=lfs merge=lfs -text " \
    && echo "PASS another pattern commits" || { echo "FAIL the second run"; exit 1; }
test "$(git --git-dir=/srv/git/empty-flow.git rev-parse main)" = "$(git rev-parse HEAD)" \
    && echo "PASS pushed" || { echo "FAIL not pushed"; exit 1; }
test "$(git status --porcelain=v1 | tr '\n' ' ')" = "A  staged.txt ?? draft.txt " \
    && echo "PASS the person's changes stay" || { echo "FAIL the person's changes"; exit 1; }
SCRIPT

step "no identity: a push to an unreachable remote, then a run that pushes it, on m1"
on "$m1" <<'SCRIPT'
set -euo pipefail
cd ~/work/empty-flow
mv /srv/git/empty-flow.git /srv/git/empty-flow.off
if gluono repo lfs set --track '*.zip' --push --yes > /tmp/push.txt 2>&1; then
    echo "FAIL the push passed"
    exit 1
fi
grep -q 'git push failed' /tmp/push.txt && echo "PASS git's push failure" || { cat /tmp/push.txt; exit 1; }
test "$(git log -1 --format=%s)" = "LFS: track *.zip in lab-nas" && echo "PASS the commit stays" || exit 1
mv /srv/git/empty-flow.off /srv/git/empty-flow.git
gluono repo lfs set --track '*.zip' --push --yes | grep -q 'Pushed the current branch.' \
    && echo "PASS the second run pushes" || { echo "FAIL the second run"; exit 1; }
test "$(git --git-dir=/srv/git/empty-flow.git rev-parse main)" = "$(git rev-parse HEAD)" \
    && echo "PASS pushed" || { echo "FAIL not pushed"; exit 1; }
gluono repo lfs set --track '*.zip' --push --yes | grep -q 'Nothing to change.' \
    && echo "PASS a third run changes nothing" || { echo "FAIL the third run"; exit 1; }
SCRIPT

step "no identity: a push-only configure_lfs, as the window sends it, pushes an earlier run's commit on m1"
on "$m1" <<'SCRIPT'
set -euo pipefail
cd ~/work/empty-flow
mv /srv/git/empty-flow.git /srv/git/empty-flow.off
if gluono repo lfs set --track '*.iso' --push --yes > /dev/null 2>&1; then
    echo "FAIL the push passed"
    exit 1
fi
mv /srv/git/empty-flow.off /srv/git/empty-flow.git
head="$(git rev-parse HEAD)"
patterns="$(git show HEAD:.gitattributes | awk '{printf "%s\"%s\"", (NR > 1 ? "," : ""), $1}')"
body="{\"host\":\"github.com\",\"repository\":\"lab/empty-flow\",\"storage\":null,\"is_site_lfs\":false,\"patterns\":[$patterns],\"is_convert\":true,\"is_push\":true,\"message\":null}"
key="$(grep -o '"machine_key": *"[0-9a-f]*"' ~/.config/gluono/secrets.json | grep -o '[0-9a-f]*"$' | tr -d '"')"
curl -fsS -u "gluono:$key" -H 'Content-Type: application/json' -d "$body" \
    http://127.0.0.1:23245/api/actions/configure_lfs > /dev/null
for _ in $(seq 1 30); do
    [ "$(git --git-dir=/srv/git/empty-flow.git rev-parse main)" = "$head" ] && break
    sleep 1
done
test "$(git --git-dir=/srv/git/empty-flow.git rev-parse main)" = "$head" \
    && echo "PASS the service pushed" || { echo "FAIL the service did not push"; exit 1; }
test "$(git rev-parse HEAD)" = "$head" && echo "PASS no new commit" || { echo "FAIL a commit was made"; exit 1; }
grep -q 'POST /api/actions/configure_lfs 200' ~/.local/state/gluono/service.log \
    && echo "PASS the action answered 200" || { echo "FAIL the action's log line"; exit 1; }
SCRIPT

step "gitignore: a .gitignore that names .gitattributes, .lfsconfig and *.data, on m1"
on "$m2" <<'SCRIPT'
set -euo pipefail
seed="$(mktemp -d)"
git init -q --bare /srv/git/ignored-flow.git
cd "$seed"
git init -q
printf '.gitattributes\n.lfsconfig\n*.data\nsecret.txt\n' > .gitignore
head -c 12582912 /dev/urandom > scan.data
sha256sum scan.data > SHA256SUMS
git add .gitignore SHA256SUMS
git add --force scan.data
git commit -q -m "Add an ignored data file."
git push -q https://github.com/lab/ignored-flow.git main
rm -rf "$seed"
SCRIPT
on "$m1" <<'SCRIPT'
set -euo pipefail
gluono repo clone lab/ignored-flow --into ~/work --yes
cd ~/work/ignored-flow
echo "the person's" > secret.txt
gluono repo lfs set --storage lab-nas --track '*.data' --push --yes > /dev/null
failed=0
check() {
    if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: expected [$3], got [$2]"; failed=1; fi
}
check "first commit" "$(git show --name-only --format= HEAD~1 | sort | tr '\n' ' ')" ".gitattributes .lfsconfig "
check "second commit" "$(git show --name-only --format= HEAD | tr '\n' ' ')" "scan.data "
check "pushed" "$(git --git-dir=/srv/git/ignored-flow.git rev-parse main)" "$(git rev-parse HEAD)"
check "the person's ignored file" "$(git ls-files secret.txt)" ""
exit "$failed"
SCRIPT
on "$m2" <<'SCRIPT'
set -euo pipefail
gluono repo clone lab/ignored-flow --into ~/work --yes
cd ~/work/ignored-flow
sha256sum -c SHA256SUMS
echo "PASS clone on m2"
SCRIPT

step "killed: a configure the system stops in its commit's hook, then one of another pattern, on m1"
on "$m1" <<'SCRIPT'
set -euo pipefail
cd ~/work/empty-flow
failed=0
check() {
    if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: expected [$3], got [$2]"; failed=1; fi
}
# Starts a configure of a pattern in a process group of its own, waits for
# its commit's hook, and stops the group with a signal.
stop_in_hook() {
    printf '#!/bin/sh\nsleep 60\n' > .git/hooks/pre-commit
    chmod +x .git/hooks/pre-commit
    set -m
    gluono repo lfs set --track "$1" --yes > /dev/null 2>&1 &
    local group=$!
    set +m
    for _ in $(seq 1 100); do pgrep -f 'sleep 60' > /dev/null && break; sleep 0.1; done
    kill "-$2" -- "-$group"
    wait "$group" || true
    rm .git/hooks/pre-commit
}
head="$(git rev-parse HEAD)"
stop_in_hook '*.killed' TERM
check "the stopped run left its change" "$(git status --porcelain=v1 .gitattributes)" "M  .gitattributes"
check "and its record" "$(ls .git/gluono-configure.json)" ".git/gluono-configure.json"
gluono repo lfs set --track '*.other' --yes > /tmp/killed.txt
grep -q 'The last configure was interrupted. This run first restores: .gitattributes.' /tmp/killed.txt \
    && echo "PASS the plan names the leftover" || { echo "FAIL the plan"; cat /tmp/killed.txt; failed=1; }
check "one commit" "$(git rev-list --count "$head"..HEAD)" "1"
check "the other pattern alone" "$(git show HEAD:.gitattributes | grep -c 'killed\|other')" "1"
check "nothing left" "$(git status --porcelain=v1 .gitattributes .lfsconfig; ls .git | grep 'gluono-' | grep -v lock || true)" ""
head="$(git rev-parse HEAD)"
stop_in_hook '*.again' KILL
check "a kill of the group leaves git's lock" "$(ls .git/index.lock)" ".git/index.lock"
gluono repo lfs set --track '*.third' --yes > /tmp/killed.txt
grep -q "Removes git's lock .git/index.lock, left by the interrupted configure." /tmp/killed.txt \
    && echo "PASS the plan names git's lock" || { echo "FAIL the lock's line"; cat /tmp/killed.txt; failed=1; }
grep -q 'The last configure was interrupted. This run first restores' /tmp/killed.txt \
    && echo "PASS the plan names the leftover" || { echo "FAIL the plan"; cat /tmp/killed.txt; failed=1; }
check "git's lock removed" "$(ls .git/index.lock 2>/dev/null || true)" ""
check "one commit" "$(git rev-list --count "$head"..HEAD)" "1"
check "the third pattern alone" "$(git show HEAD:.gitattributes | grep -c 'again\|third')" "1"
check "nothing left" "$(git status --porcelain=v1 .gitattributes .lfsconfig; ls .git | grep 'gluono-' | grep -v lock || true)" ""
touch .git/index.lock
if gluono repo lfs set --track '*.fourth' --yes > /tmp/locked.txt 2>&1; then
    echo "FAIL a run passed a lock of git's with no stopped run"; failed=1
else
    grep -q 'index.lock' /tmp/locked.txt && echo "PASS git's words name a lock with no stopped run" \
        || { cat /tmp/locked.txt; failed=1; }
fi
check "a lock with no stopped run stays" "$(ls .git/index.lock)" ".git/index.lock"
rm .git/index.lock
exit "$failed"
SCRIPT

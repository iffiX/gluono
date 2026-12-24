#!/usr/bin/env bash
# The command line suite: the commands that put a repository on a storage,
# run on two lab machines with the real `gluono serve`, and a directory both
# machines mount as the storage.
#
#   command_line_check.sh <NNN> <old|new>     build, bring the lab up, run, take it down
#
# It builds the release program on this machine, starts the lab of round NNN
# and variant, copies the program into m1 and m2, and on each writes the
# site github.com of account lab, runs `gluono install --yes`, stores the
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
gluono install --yes > /dev/null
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

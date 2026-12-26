#!/usr/bin/env bash
# The progress of a configure on the command line: `gluono repo lfs set
# --push` of a repository of 320 large files, on one lab machine with the
# real `gluono serve`, to a directory storage and to the lab's MinIO.
#
#   progress_check.sh <NNN> <old|new>     build, bring the lab up, run, take it down
#
# It builds the release program on this machine, starts the lab of round NNN
# and variant, copies the program into m1, writes the site github.com of
# account lab, runs `gluono init --yes`, stores the site's token lab-token,
# adds the directory /srv/git/nas as lab-nas and the MinIO bucket as
# lab-minio, and waits for the service. git reaches
# https://github.com/lab/<repo>.git at file:///srv/git/<repo>.git through an
# `insteadOf` of the person's own. For each storage:
#
#   terminal   a repository whose 320 files of 512 KB were committed the old
#              way is cloned with `repo clone` and configured with
#              `repo lfs set --push` under `script`, a terminal; its standard
#              error shows the push's line `Pushing: <percent>% (<done>/320
#              LFS objects)` at least three times, rising to 320
#   pipe       a second such repository configured with its outputs in
#              files: no progress line, and the push made
#
# The lab is taken down when the suite ends, whether it passed or not.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"
NAS=/srv/git/nas
OBJECTS=320

usage() {
    sed -n '2,6p' "$0" | sed 's/^# \{0,1\}//' >&2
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

# Runs a bash script on a machine as its user.
on() {
    local machine="$1"
    shift
    docker exec -i "$@" "$machine" bash -s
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

step "site, install, storages and service on m1"
docker cp "$program" "$m1:/usr/local/bin/gluono"
on "$m1" <<SCRIPT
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
printf '12345678\n' | gluono storage add --yes --kind s3 --provider minio \
    --endpoint http://minio:9000 --bucket gluono --access-key-id gluono --name lab-minio
for _ in \$(seq 1 60); do
    grep -q ' start 127.0.0.1:23245' ~/.local/state/gluono/service.log 2>/dev/null && break
    sleep 0.5
done
grep -q ' start 127.0.0.1:23245' ~/.local/state/gluono/service.log
git --version
git lfs version
SCRIPT

# Makes a bare repository of 320 files of 512 KB committed the old way, and
# clones it with `gluono repo clone` into ~/work.
seed() {
    local repo="$1"
    on "$m1" <<SCRIPT
set -euo pipefail
seed="\$(mktemp -d)"
rm -rf /srv/git/$repo.git ~/work/$repo
git init -q --bare /srv/git/$repo.git
cd "\$seed"
git init -q
for index in \$(seq 1 $OBJECTS); do head -c 524288 /dev/urandom > model-\$index.bin; done
git add -A
git commit -q -m "Add large files before LFS."
git push -q https://github.com/lab/$repo.git main
cd ~
rm -rf "\$seed"
mkdir -p ~/work
gluono repo clone lab/$repo --into ~/work --yes > /dev/null 2>&1
SCRIPT
}

failed=0
for storage in lab-nas lab-minio; do
    repo="progress-tty-$storage"
    step "terminal: repo lfs set --push of $OBJECTS objects to $storage under script"
    seed "$repo"
    if ! on "$m1" <<SCRIPT
set -euo pipefail
cd ~/work/$repo
started="\$(date +%s)"
script -qefc "gluono repo lfs set --storage $storage --track '*.bin' --push --yes" /tmp/$repo.tty \
    < /dev/null > /dev/null
echo "took \$(( \$(date +%s) - started )) s"
counts="\$(tr '\r' '\n' < /tmp/$repo.tty | sed -n 's/^Pushing: [0-9]*% (\([0-9]*\)\/$OBJECTS LFS objects).*/\1/p' | uniq)"
echo "push lines: \$(echo "\$counts" | wc -l), counts: \$(echo \$counts)"
tr '\r' '\n' < /tmp/$repo.tty | grep -a '^Pushing: ' | sed -n '1p;\$p'
distinct="\$(echo "\$counts" | sort -n | uniq | wc -l)"
last="\$(echo "\$counts" | tail -1)"
sorted="\$(echo "\$counts" | sort -n | tr '\n' ' ')"
[ "\$distinct" -ge 3 ] || { echo "FAIL fewer than 3 distinct counts"; exit 1; }
[ "\$last" = "$OBJECTS" ] || { echo "FAIL the last count is \$last"; exit 1; }
[ "\$sorted" = "\$(echo "\$counts" | tr '\n' ' ')" ] || { echo "FAIL the counts fall"; exit 1; }
grep -aq 'Pushed the current branch.' /tmp/$repo.tty || { echo "FAIL no push"; exit 1; }
[ "\$(git rev-parse HEAD)" = "\$(git --git-dir=/srv/git/$repo.git rev-parse main)" ] \
    || { echo "FAIL the remote lacks HEAD"; exit 1; }
echo "PASS terminal $storage"
SCRIPT
    then
        failed=1
    fi

    repo="progress-pipe-$storage"
    step "pipe: repo lfs set --push of $OBJECTS objects to $storage with its outputs in files"
    seed "$repo"
    if ! on "$m1" <<SCRIPT
set -euo pipefail
cd ~/work/$repo
gluono repo lfs set --storage $storage --track '*.bin' --push --yes > /tmp/$repo.out 2> /tmp/$repo.err
echo "standard output:"
cat /tmp/$repo.out
echo "standard error: \$(wc -c < /tmp/$repo.err) bytes"
if grep -aqE 'Pushing|Committing|Converting|Uploading|LFS objects' /tmp/$repo.out /tmp/$repo.err; then
    echo "FAIL a progress line in a file"
    exit 1
fi
grep -q 'Pushed the current branch.' /tmp/$repo.out || { echo "FAIL no push"; exit 1; }
echo "PASS pipe $storage"
SCRIPT
    then
        failed=1
    fi
done
exit "$failed"

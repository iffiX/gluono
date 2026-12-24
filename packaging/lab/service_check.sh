#!/usr/bin/env bash
# The service suite: real git and git-lfs push and clone through `gluono
# serve` on two lab machines, against the lab's MinIO and a directory both
# machines mount, with nothing standing in.
#
#   service_check.sh <NNN> <old|new>     build, bring the lab up, run, take it down
#   service_check.sh <NNN> <old|new> <release directory> [<install.sh option>...]
#
# It builds the release program on this machine, starts the lab of round NNN
# and variant, copies the program into m1 and m2, and on each runs
# `gluono install --yes`, `gluono storage add` (MinIO as lab-minio, the
# directory /srv/git/nas as lab-nas and again as lab-nas-down), waits for
# the service the install started, and starts it again so that it purges
# the storages just added. Given a directory of a release's files, it builds nothing:
# m1 and m2 install Gluono from that directory with its install.sh, --yes and
# the options given, on a machine with a desktop. The cases, each printed
# under its own heading:
#
#   purge         an object trashed 31 days ago in the directory is gone
#                 after the services start, and one trashed now stays
#   minio, nas    push_repo.sh on m1 with a 1 MB and a 200 MB file, and
#                 clone_check.sh on m2, timed
#   wrong key     a push whose credential helper returns a wrong key, timed
#   corrupt       a push of an object whose bytes no longer match its oid at
#                 the same size: its exit code, its last lines, the time, and
#                 whether the remote and the directory got anything
#   two addresses .lfsconfig with url (lab-nas-down) and pushurl (lab-nas),
#                 and the batch requests each machine's service logged
#   sub-folder    a repository whose only tracked pattern is in
#                 assets/.gitattributes: push on m1, `gluono repo lfs show`, the
#                 objects stored, and clone_check.sh on m2
#   stopped       a clone on m2 while its service is stopped, word for word
#   unknown       a push to a storage m1 lacks, and again with the window's
#                 language zh-CN and the service under LC_ALL=zh_CN.UTF-8:
#                 git-lfs prints the English message both times
#   300 objects   a push of 300 objects of 1 MB to MinIO, timed, with the
#                 time from the first batch answer to the last signed PUT
#   stop          SIGTERM to each service, its exit code and last log line
#
# The lab is taken down when the suite ends, whether it passed or not.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"
SERVICE=http://127.0.0.1:23245
NAS=/srv/git/nas
LAB_KEY_ID="gluono"
LAB_KEY_SECRET="12345678"
PURGE_OLD=$(printf '1%.0s' $(seq 64))
PURGE_YOUNG=$(printf '2%.0s' $(seq 64))

usage() {
    sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

step() {
    echo
    echo "== $*"
}

[[ $# -ge 2 && "$1" =~ ^[0-9]{3}$ && ( "$2" == old || "$2" == new ) ]] || usage
round="$1"
variant="$2"
release="${3:-}"
install_options=("${@:4}")
[[ -z "$release" || -f "$release/SHA256SUMS" ]] || usage
p="glu${round}-${variant}"
m1="$p-m1"
m2="$p-m2"

# The PATH of every command on a machine. The headless package installs
# gluono into ~/.local/bin.
MACHINE_PATH=/home/user/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

# Runs a bash script on a machine as its user.
on() {
    local machine="$1"
    shift
    docker exec -i -e "PATH=$MACHINE_PATH" "$@" "$machine" bash -s
}

# Starts the service on a machine, with the environment given, and waits up
# to 30 seconds for its start line.
start_service() {
    local machine="$1"
    shift
    docker exec -d -e "PATH=$MACHINE_PATH" "$@" "$machine" sh -c 'echo $$ > /tmp/serve.pid; exec gluono serve >> /tmp/serve.out 2>&1'
    wait_for_service "$machine"
}

# Waits up to 30 seconds for the service on a machine to log more starts
# than stops, and keeps the process id of the service an install started.
wait_for_service() {
    on "$1" <<'SCRIPT'
for _ in $(seq 1 60); do
    starts=$(grep -c ' start 127.0.0.1:23245' /home/user/.local/state/gluono/service.log 2>/dev/null || true)
    stops=$(grep -c ' stop$' /home/user/.local/state/gluono/service.log 2>/dev/null || true)
    if [ "$starts" -gt "$stops" ]; then
        [ -s /tmp/serve.pid ] || pgrep -u "$(id -u)" -x gluono > /tmp/serve.pid
        exit 0
    fi
    sleep 0.5
done
echo "the service did not start" >&2
cat /home/user/.local/state/gluono/service.log >&2
exit 1
SCRIPT
}

# Stops the service on a machine with SIGTERM, waits up to 40 seconds for its
# exit, and prints its exit code and last log line.
stop_service() {
    on "$1" <<'SCRIPT'
pid=$(cat /tmp/serve.pid)
rm -f /tmp/serve.pid
kill -TERM "$pid"
for _ in $(seq 1 80); do
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.5
done
if kill -0 "$pid" 2>/dev/null; then
    echo "the service did not stop" >&2
    exit 1
fi
echo "service stopped: last log line: $(tail -n 1 /home/user/.local/state/gluono/service.log | cut -d' ' -f2-)"
SCRIPT
}

finish() {
    "$HERE/lab.sh" down "$round" "$variant" >/dev/null 2>&1 || true
}

if [[ -z "$release" ]]; then
    step "build the release program"
    (cd "$CHECKOUT" && cargo build -q -p gluono --release)
    program="${CARGO_TARGET_DIR:-$CHECKOUT/target}/release/gluono"
fi

step "lab up"
trap finish EXIT
"$HERE/lab.sh" up "$round" "$variant"

step "purge: an object trashed 31 days ago and one trashed now, in the directory"
on "$m1" <<SCRIPT
set -euo pipefail
mkdir -p $NAS/_gluono/trash/lab/r-old
printf old > $NAS/_gluono/trash/lab/r-old/$PURGE_OLD
touch -d '31 days ago' $NAS/_gluono/trash/lab/r-old/$PURGE_OLD
printf young > $NAS/_gluono/trash/lab/r-old/$PURGE_YOUNG
SCRIPT

step "install, storages and service on m1 and m2"
for machine in "$m1" "$m2"; do
    if [[ -z "$release" ]]; then
        docker cp "$program" "$machine:/usr/local/bin/gluono"
    else
        docker cp "$release" "$machine:/tmp/release"
        on "$machine" -e GLUONO_ASSET_DIR=/tmp/release -e XDG_CURRENT_DESKTOP=lab <<SCRIPT
set -euo pipefail
sh /tmp/release/install.sh --yes ${install_options[*]} | grep '^Install'
echo "\$(hostname): \$(command -v gluono), \$(gluono --version)"
SCRIPT
    fi
    on "$machine" <<SCRIPT
set -euo pipefail
git config --global user.name "Lab User"
git config --global user.email "user@lab.invalid"
git config --global init.defaultBranch main
gluono install --yes > /dev/null
mkdir -p $NAS
printf '%s\n' "$LAB_KEY_SECRET" | gluono storage add --yes --kind s3 --provider minio \
    --endpoint http://minio:9000 --bucket gluono --access-key-id "$LAB_KEY_ID" --name lab-minio
gluono storage add --yes --kind directory --path $NAS --name lab-nas
gluono storage add --yes --kind directory --path $NAS --name lab-nas-down
gluono storage list
SCRIPT
    wait_for_service "$machine"
    # The service purges at its start, and the one the install started had
    # no storage yet.
    stop_service "$machine" > /dev/null
    start_service "$machine"
done
on "$m1" <<'SCRIPT'
gluono settings show | sed -n '1,2p;7,8p'
SCRIPT

step "purge: the trash after the services start"
for machine in "$m1" "$m2"; do
    on "$machine" <<'SCRIPT'
for _ in $(seq 1 50); do
    [ "$(grep -c ' purge lab-nas' /home/user/.local/state/gluono/service.log)" -ge 2 ] && break
    sleep 0.2
done
grep ' purge ' /home/user/.local/state/gluono/service.log | cut -d' ' -f2- | sed "s/^/$(hostname): /"
SCRIPT
done
on "$m1" <<SCRIPT
for name in $PURGE_OLD $PURGE_YOUNG; do
    if [ -e $NAS/_gluono/trash/lab/r-old/\$name ]; then echo "\${name:0:8}: present"; else echo "\${name:0:8}: gone"; fi
done
SCRIPT

for storage in lab-minio lab-nas; do
    repo="r-$storage"
    step "$storage: push of 1 MB and 200 MB on m1, clone on m2"
    on "$m1" <<SCRIPT
set -euo pipefail
start=\$(date +%s%N)
/lab/push_repo.sh $SERVICE $storage $repo 1 200 2>&1 | grep -v '^To \|^ \* \|^branch' || true
git -C "\$HOME/work/$repo" ls-remote origin main > /dev/null
echo "push: \$(( (\$(date +%s%N) - start) / 1000000 )) ms"
SCRIPT
    on "$m2" <<SCRIPT
set -euo pipefail
start=\$(date +%s%N)
/lab/clone_check.sh $repo
echo "clone: \$(( (\$(date +%s%N) - start) / 1000000 )) ms"
SCRIPT
done
on "$m1" <<SCRIPT
echo "objects in $NAS/lab/r-lab-nas: \$(find $NAS/lab/r-lab-nas -type f | wc -l)"
SCRIPT
docker exec "$p-minio" curl -fsS --aws-sigv4 "aws:amz:us-east-1:s3" --user "$LAB_KEY_ID:$LAB_KEY_SECRET" \
    -H "x-amz-content-sha256: UNSIGNED-PAYLOAD" \
    "http://127.0.0.1:9000/gluono?list-type=2&prefix=lab/r-lab-minio/" |
    grep -o '<Key>[^<]*</Key><LastModified>[^<]*</LastModified><ETag>[^<]*</ETag><Size>[0-9]*' |
    sed 's/<Key>\([^<]*\)<.*<Size>\(.*\)/minio: \1 \2/'

step "wrong key: a push whose helper returns a wrong key"
on "$m1" <<'SCRIPT'
set -uo pipefail
cd "$HOME/work/r-lab-nas"
head -c 1000 /dev/urandom > extra.bin
git add extra.bin
git commit -q -m "Add one more file."
start=$(date +%s%N)
GIT_TERMINAL_PROMPT=0 timeout 60 git \
    -c credential.http://127.0.0.1:23245.helper= \
    -c 'credential.http://127.0.0.1:23245.helper=!f() { echo username=gluono; echo password=wrong; }; f' \
    push origin main 2>&1 | tail -n 4
code=${PIPESTATUS[0]}
echo "exit $code after $(( ($(date +%s%N) - start) / 1000000 )) ms"
git reset -q --hard HEAD~1
exit 0
SCRIPT

step "corrupt: a push of an object whose bytes no longer match its oid"
on "$m1" <<'SCRIPT'
set -uo pipefail
work="$HOME/work/r-corrupt"
rm -rf "$work" /srv/git/r-corrupt.git /srv/git/nas/lab/r-corrupt
git init -q --bare /srv/git/r-corrupt.git
git init -q "$work"
cd "$work"
printf '[lfs]\n\turl = http://127.0.0.1:23245/s/lab-nas/lab/r-corrupt\n' > .lfsconfig
echo '*.bin filter=lfs diff=lfs merge=lfs -text' > .gitattributes
head -c 2000000 /dev/urandom > file1.bin
git add .
git commit -q -m "Add a file."
oid=$(git cat-file -p :file1.bin | sed -n 's/^oid sha256://p')
object=".git/lfs/objects/${oid:0:2}/${oid:2:2}/$oid"
chmod u+w "$object"
printf X | dd of="$object" bs=1 seek=100 conv=notrunc status=none
git remote add origin file:///srv/git/r-corrupt.git
start=$(date +%s%N)
git push origin main 2>&1 | grep -v '^Uploading' | sed "s/$oid/<oid>/g" | tail -n 3
code=${PIPESTATUS[0]}
echo "exit $code after $(( ($(date +%s%N) - start) / 1000000 )) ms"
echo "main in the remote: $(git -C /srv/git/r-corrupt.git rev-parse -q --verify main > /dev/null && echo yes || echo no)"
echo "objects in /srv/git/nas/lab/r-corrupt: $(find /srv/git/nas/lab/r-corrupt -type f 2> /dev/null | wc -l)"
exit 0
SCRIPT

step "two addresses: url names lab-nas-down, pushurl names lab-nas"
on "$m1" <<SCRIPT
set -euo pipefail
work="\$HOME/work/r-two"
rm -rf "\$work" /srv/git/r-two.git
git init -q --bare /srv/git/r-two.git
git init -q "\$work"
cd "\$work"
printf '[lfs]\n\turl = %s/s/lab-nas-down/lab/r-two\n\tpushurl = %s/s/lab-nas/lab/r-two\n' $SERVICE $SERVICE > .lfsconfig
echo '*.bin filter=lfs diff=lfs merge=lfs -text' > .gitattributes
head -c 2000000 /dev/urandom > file1.bin
sha256sum ./*.bin > SHA256SUMS
git add .
git commit -q -m "Add a file."
git remote add origin file:///srv/git/r-two.git
git push -q -u origin main 2>&1 | grep -v '^branch' || true
echo "m1 service: \$(grep -o 'POST /s/[^ ]*/r-two/objects/batch [0-9]*' /home/user/.local/state/gluono/service.log | sort | uniq -c | tr -s ' ')"
SCRIPT
on "$m2" <<'SCRIPT'
set -euo pipefail
/lab/clone_check.sh r-two
echo "m2 service: $(grep -o 'POST /s/[^ ]*/r-two/objects/batch [0-9]*' /home/user/.local/state/gluono/service.log | sort | uniq -c | tr -s ' ')"
SCRIPT

step "sub-folder: the only tracked pattern is in assets/.gitattributes"
on "$m1" <<SCRIPT
set -euo pipefail
work="\$HOME/work/r-sub"
rm -rf "\$work" /srv/git/r-sub.git $NAS/lab/r-sub
git init -q --bare /srv/git/r-sub.git
git init -q "\$work"
cd "\$work"
printf '[lfs]\n\turl = %s/s/lab-nas/lab/r-sub\n' $SERVICE > .lfsconfig
mkdir assets
echo '*.bin filter=lfs diff=lfs merge=lfs -text' > assets/.gitattributes
head -c 2000000 /dev/urandom > assets/texture.bin
head -c 3000 /dev/urandom > top.bin
sha256sum assets/texture.bin top.bin > SHA256SUMS
git add .
git commit -q -m "Add a texture."
git remote add origin file:///srv/git/r-sub.git
git push -q -u origin main 2>&1 | grep -v '^branch' || true
gluono repo lfs show | sed -n '3p;\$p'
echo "objects in $NAS/lab/r-sub: \$(find $NAS/lab/r-sub -type f | wc -l)"
echo "texture.bin in the remote: \$(git -C /srv/git/r-sub.git cat-file -s HEAD:assets/texture.bin) bytes"
SCRIPT
on "$m2" <<'SCRIPT'
set -euo pipefail
dest="$HOME/clones/r-sub"
rm -rf "$dest"
git clone -q file:///srv/git/r-sub.git "$dest"
cd "$dest"
sha256sum -c --quiet SHA256SUMS
echo "clone: $(wc -l < SHA256SUMS) files match, texture.bin $(wc -c < assets/texture.bin) bytes"
SCRIPT

step "stopped: a clone on m2 while its service is stopped"
stop_service "$m2"
on "$m2" <<'SCRIPT'
set -uo pipefail
rm -rf /tmp/stopped
cd /tmp
git clone file:///srv/git/r-lab-nas.git /tmp/stopped 2>&1 | sed 's/[0-9]\{8\}T[0-9.]*\.log/<time>.log/'
echo "exit ${PIPESTATUS[0]}, files in the working tree: $(cd /tmp/stopped && find . -path ./.git -prune -o -type f -print | sort | tr '\n' ' ')"
exit 0
SCRIPT
start_service "$m2"

step "unknown: a push to a storage m1 lacks"
on "$m1" <<SCRIPT
set -uo pipefail
/lab/push_repo.sh $SERVICE no-such r-unknown 1 2>&1 | grep -iE 'no storage|batch|error' | head -n 3
exit 0
SCRIPT
stop_service "$m1"
on "$m1" <<<"gluono settings set --language zh-CN --yes"
start_service "$m1" -e LC_ALL=zh_CN.UTF-8
on "$m1" <<'SCRIPT'
set -uo pipefail
export LC_ALL=zh_CN.UTF-8
gluono settings show | tail -n 3
cd "$HOME/work/r-unknown"
git push -u origin main 2>&1 | grep -iE 'no-such|batch|error' | head -n 3
exit 0
SCRIPT
stop_service "$m1"
start_service "$m1"

step "300 objects: a push of 300 objects of 1 MB to MinIO"
on "$m1" <<SCRIPT
set -euo pipefail
sizes=\$(for _ in \$(seq 1 300); do printf '1 '; done)
before=\$(grep -c 'objects/batch' /home/user/.local/state/gluono/service.log)
start=\$(date +%s%N)
GIT_TRACE=1 /lab/push_repo.sh $SERVICE lab-minio r-300 \$sizes > /tmp/trace300.log 2>&1
echo "push of 300 objects: \$(( (\$(date +%s%N) - start) / 1000000 )) ms"
echo "batch requests: \$(( \$(grep -c 'objects/batch' /home/user/.local/state/gluono/service.log) - before ))"
echo "git-lfs concurrenttransfers: \$(git -C "\$HOME/work/r-300" config lfs.concurrenttransfers || echo 'unset, default 8')"
awk '
    function seconds(clock,    part) {
        split(clock, part, ":")
        return part[1] * 3600 + part[2] * 60 + part[3]
    }
    / trace git-lfs: HTTP: POST http:\/\/127\.0\.0\.1:23245\/.*\/objects\/batch\$/ { pending = 1; next }
    pending && / trace git-lfs: HTTP: 200\$/ {
        if (first == "") first = seconds(\$1)
        pending = 0
    }
    / trace git-lfs: HTTP: PUT http:\/\/minio:9000\// {
        put = seconds(\$1)
        if (put > last) last = put
        count++
    }
    END {
        printf "signed PUTs started: %d, the last one %.1f s after the first batch answer\n", count, last - first
    }
' /tmp/trace300.log
rm -f /tmp/trace300.log
SCRIPT
on "$m2" <<'SCRIPT'
set -euo pipefail
start=$(date +%s%N)
/lab/clone_check.sh r-300
echo "clone: $(( ($(date +%s%N) - start) / 1000000 )) ms"
SCRIPT

step "stop: SIGTERM to each service"
stop_service "$m1"
stop_service "$m2"
for machine in "$m1" "$m2"; do
    on "$machine" <<'SCRIPT'
key=$(sed -n 's/.*"machine_key": "\([0-9a-f]*\)".*/\1/p' "$HOME/.config/gluono/secrets.json")
log="$HOME/.local/state/gluono/service.log"
echo "$(hostname): log lines $(wc -l < "$log"), machine key in the log: $(grep -c "$key" "$log"), X-Amz in the log: $(grep -c 'X-Amz' "$log")"
SCRIPT
done

step "service suite: every case ran"

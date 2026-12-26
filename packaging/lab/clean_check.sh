#!/usr/bin/env bash
# The clean suite: real git and git-lfs push through `gluono serve` on m1
# (machine A), a clean at once, the take-back by m2 (machine B), whose
# branch never pushed uses the old version, the take-back by a download of a
# fresh clone C, and the emptying of the trash on B. One repository is on
# the lab's MinIO, one on a directory both machines mount, and one on the
# lab's OpenSSH server, signed in by a key on A and by a password on B.
#
#   clean_check.sh <NNN> <old|new>     build, bring the lab up, run, take it down
#
# The cases, each printed under its own heading:
#
#   push          data.bin at v1, pushed, then at v2, pushed, from A
#   branch on B   a clone on B with a branch at v1's commit, never pushed
#   clean         `gluono repo lfs clean --yes` on A: v1 moves at once
#   plan on B     `gluono storage clean --dry-run` and the window's plan on
#                 B: nothing moves, nothing comes back
#   service on B  B's service starts again: v1 is back at its key
#   clean again   A cleans again: v1 moves again
#   download by C a fresh clone on A checks out v1's commit: git-lfs gets v1
#                 and the trash lacks it
#   emptying on B A cleans a third time, B empties the trash: v1 comes back
#   clone         clone_check.sh on m2 for each repository
#
# The lab is taken down when the suite ends, whether it passed or not.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"
SERVICE=http://127.0.0.1:23245
NAS=/srv/git/nas
LAB_KEY_ID="gluono"
LAB_KEY_SECRET="12345678"
# The PATH of every command on a machine.
MACHINE_PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

usage() {
    sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//' >&2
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
    docker exec -i -e "PATH=$MACHINE_PATH" "$@" "$machine" bash -s
}

# Waits up to 30 seconds for the service on a machine to log more starts
# than stops.
wait_for_service() {
    on "$1" <<'SCRIPT'
for _ in $(seq 1 60); do
    starts=$(grep -c ' start 127.0.0.1:23245' /home/user/.local/state/gluono/service.log 2>/dev/null || true)
    stops=$(grep -c ' stop$' /home/user/.local/state/gluono/service.log 2>/dev/null || true)
    [ "$starts" -gt "$stops" ] && exit 0
    sleep 0.5
done
echo "the service did not start" >&2
exit 1
SCRIPT
}

# Sends a request of the S3 API from inside the MinIO container.
s3() {
    docker exec "$p-minio" curl -fsS --aws-sigv4 "aws:amz:us-east-1:s3" \
        --user "$LAB_KEY_ID:$LAB_KEY_SECRET" -H "x-amz-content-sha256: UNSIGNED-PAYLOAD" "$@"
}

finish() {
    "$HERE/lab.sh" down "$round" "$variant" >/dev/null 2>&1 || true
}

step "build the program"
(cd "$CHECKOUT" && cargo build -q -p gluono)
program="${CARGO_TARGET_DIR:-$CHECKOUT/target}/debug/gluono"

step "lab up"
trap finish EXIT
"$HERE/lab.sh" up "$round" "$variant"

step "install and storages on m1 and m2"
for machine in "$m1" "$m2"; do
    docker cp "$program" "$machine:/usr/local/bin/gluono"
    on "$machine" <<SCRIPT
set -euo pipefail
git config --global user.name "Lab User"
git config --global user.email "user@lab.invalid"
git config --global init.defaultBranch main
git config --global url."file:///srv/git/".insteadOf https://github.com/
git config --global protocol.file.allow always
gluono init --yes > /dev/null
mkdir -p $NAS
printf '%s\n' "$LAB_KEY_SECRET" | gluono storage add --yes --kind s3 --provider minio \
    --endpoint http://minio:9000 --bucket gluono --access-key-id "$LAB_KEY_ID" --name lab-minio
gluono storage add --yes --kind directory --path $NAS --name lab-nas
if [ "\$(hostname)" = m1 ]; then
    gluono storage add --yes --kind sftp --host sftp --user user --path /srv/gluono \
        --key-file ~/.ssh/id_ed25519 --name lab-sftp
else
    printf '123\n' | gluono storage add --yes --kind sftp --host sftp --user user --path /srv/gluono --name lab-sftp
fi
echo "\$(hostname): git \$(git --version | cut -d' ' -f3), \$(git lfs version | cut -d' ' -f1)"
SCRIPT
    wait_for_service "$machine"
done
on "$m1" <<SCRIPT
echo "after storage add, the directory holds: [\$(ls -A $NAS | tr '\n' ' ')]"
SCRIPT

step "push: data.bin at v1, pushed, then at v2, pushed, from A"
on "$m1" <<SCRIPT
set -euo pipefail
for storage in lab-nas lab-minio lab-sftp; do
    repo="t-\$storage"
    rm -rf /srv/git/lab/\$repo.git ~/work/\$repo
    mkdir -p /srv/git/lab ~/work
    git init -q --bare /srv/git/lab/\$repo.git
    git init -q ~/work/\$repo
    cd ~/work/\$repo
    printf '[lfs]\n\turl = $SERVICE/s/%s/lab/%s\n' "\$storage" "\$repo" > .lfsconfig
    echo '*.bin filter=lfs diff=lfs merge=lfs -text' > .gitattributes
    git remote add origin https://github.com/lab/\$repo.git
    for version in 1 2; do
        head -c 1048576 /dev/urandom > data.bin
        sha256sum data.bin > SHA256SUMS
        git add -A
        git commit -q -m "Version \$version."
        git push -q -u origin main 2>&1 | tail -n 1
        [ \$version -eq 2 ] || echo "\$(sha256sum data.bin | cut -d' ' -f1) \$(git rev-parse HEAD)" > /srv/git/lab/\$repo.v1
    done
    read -r oid commit < /srv/git/lab/\$repo.v1
    echo "\$repo: v1 \${oid:0:12} at \${commit:0:10}, pushed \$(git rev-list --count HEAD) commits"
done
SCRIPT

# Prints where v1 of a repository is: at its key, in the trash, or neither.
where_v1() {
    local storage="$1"
    local repo="t-$storage"
    local oid
    oid="$(docker exec "$m1" cut -d' ' -f1 "/srv/git/lab/$repo.v1")"
    local key="lab/$repo/${oid:0:2}/${oid:2:2}/$oid"
    local trash="_gluono/trash/lab/$repo/$oid"
    local at_key=no in_trash=no
    if [[ "$storage" == lab-nas ]]; then
        docker exec "$m1" test -f "$NAS/$key" && at_key=yes
        docker exec "$m1" test -f "$NAS/$trash" && in_trash=yes
    elif [[ "$storage" == lab-sftp ]]; then
        docker exec "$p-sftp" test -f "/srv/gluono/$key" && at_key=yes
        docker exec "$p-sftp" test -f "/srv/gluono/$trash" && in_trash=yes
    else
        s3 -o /dev/null -I "http://127.0.0.1:9000/gluono/$key" 2>/dev/null && at_key=yes
        s3 -o /dev/null -I "http://127.0.0.1:9000/gluono/$trash" 2>/dev/null && in_trash=yes
    fi
    echo "$storage v1 ${oid:0:12}: at its key $at_key, in the trash $in_trash"
}

step "branch on B: a clone with a branch at v1's commit, never pushed"
on "$m2" <<'SCRIPT'
set -euo pipefail
mkdir -p ~/work
for storage in lab-nas lab-minio lab-sftp; do
    repo="t-$storage"
    rm -rf ~/work/$repo
    git clone -q https://github.com/lab/$repo.git ~/work/$repo
    read -r oid commit < /srv/git/lab/$repo.v1
    git -C ~/work/$repo branch b-only "$commit"
    echo "$repo on B: branches $(git -C ~/work/$repo branch --format='%(refname:short)' | tr '\n' ' ')upstream of b-only: $(git -C ~/work/$repo rev-parse --abbrev-ref b-only@{upstream} 2>/dev/null || echo none)"
done
config=~/.config/gluono/config.json
sed -i 's|"repositories": \[\]|"repositories": [{"host": "github.com", "name": "lab/t-lab-nas", "folder": "/home/user/work/t-lab-nas"}, {"host": "github.com", "name": "lab/t-lab-minio", "folder": "/home/user/work/t-lab-minio"}, {"host": "github.com", "name": "lab/t-lab-sftp", "folder": "/home/user/work/t-lab-sftp"}]|' $config
echo "local folders recorded on B: $(grep -o '"folder"' $config | wc -l)"
SCRIPT

step "clean on A: v1 moves at once"
on "$m1" <<'SCRIPT'
set -euo pipefail
for storage in lab-nas lab-minio lab-sftp; do
    cd ~/work/t-$storage
    gluono repo lfs clean --yes | grep -E '^(Moved|Nothing)'
done
SCRIPT
where_v1 lab-nas
where_v1 lab-minio
where_v1 lab-sftp

step "plan on B: the dry run and the window's plan move nothing and take nothing back"
on "$m2" <<'SCRIPT'
set -euo pipefail
for storage in lab-nas lab-minio lab-sftp; do
    gluono storage clean $storage --dry-run | grep -E '^(Nothing|Total|lab/)' || true
done
SCRIPT
key="$(docker exec "$m2" cat /home/user/.config/gluono/secrets.json | python3 -I -c 'import json,sys;print(json.load(sys.stdin)["machine_key"])')"
# Prints the field of a storage in B's state document.
b_state() {
    docker exec "$m2" curl -fsS -u "gluono:$key" http://127.0.0.1:23245/api/state |
        python3 -I -c "import json,sys;s=[x for x in json.load(sys.stdin)['storages'] if x['name']=='$1'][0];print($2)"
}
for storage in lab-nas lab-minio lab-sftp; do
    docker exec "$m2" curl -fsS -u "gluono:$key" -H 'Content-Type: application/json' \
        -d "{\"storage\": \"$storage\"}" http://127.0.0.1:23245/api/actions/plan_clean > /dev/null
    for _ in $(seq 1 120); do
        [ "$(b_state $storage "int(s['job'] is None and s['clean'] is not None)")" = 1 ] && break
        sleep 0.5
    done
    echo "$storage page plan on B: objects $(b_state $storage "s['clean']['objects']")"
done
unset key
echo "take back lines on B so far: $(docker exec "$m2" grep -c ' take back ' /home/user/.local/state/gluono/service.log || true)"
where_v1 lab-nas
where_v1 lab-minio
where_v1 lab-sftp

step "service on B: it starts again and takes v1 back"
on "$m2" <<'SCRIPT'
set -euo pipefail
log=~/.local/state/gluono/service.log
purges=$(grep -c ' purge lab-nas ' $log || true)
pkill -TERM -u "$(id -u)" -x gluono || true
for _ in $(seq 1 80); do pgrep -u "$(id -u)" -x gluono > /dev/null || break; sleep 0.5; done
setsid gluono serve >> /tmp/serve.out 2>&1 < /dev/null &
for _ in $(seq 1 120); do
    [ "$(grep -c ' purge lab-sftp ' $log || true)" -gt "$purges" ] && break
    sleep 0.5
done
grep -E ' take back | purge lab-' $log | tail -n 4 | cut -d' ' -f2-
SCRIPT
where_v1 lab-nas
where_v1 lab-minio
where_v1 lab-sftp

step "clean again on A: v1 moves again"
on "$m1" <<'SCRIPT'
set -euo pipefail
for storage in lab-nas lab-minio lab-sftp; do
    cd ~/work/t-$storage
    gluono repo lfs clean --yes | grep -E '^(Moved|Nothing)'
done
SCRIPT
where_v1 lab-nas
where_v1 lab-minio
where_v1 lab-sftp

step "download by C: a fresh clone on A checks out v1's commit"
on "$m1" <<'SCRIPT'
set -euo pipefail
mkdir -p ~/c
for storage in lab-nas lab-minio lab-sftp; do
    repo="t-$storage"
    rm -rf ~/c/$repo
    git clone -q https://github.com/lab/$repo.git ~/c/$repo
    read -r oid commit < /srv/git/lab/$repo.v1
    git -C ~/c/$repo checkout -q "$commit"
    got=$(sha256sum ~/c/$repo/data.bin | cut -d' ' -f1)
    [ "$got" = "$oid" ] && echo "$repo: C has v1, SHA-256 matches the pushed file" || { echo "$repo: C has $got, not $oid"; exit 1; }
done
grep ' take back ' ~/.local/state/gluono/service.log | cut -d' ' -f2-
SCRIPT
where_v1 lab-nas
where_v1 lab-minio
where_v1 lab-sftp

step "emptying on B: A cleans a third time, B empties the trash"
on "$m1" <<'SCRIPT'
set -euo pipefail
for storage in lab-nas lab-minio lab-sftp; do
    cd ~/work/t-$storage
    gluono repo lfs clean --yes | grep -E '^(Moved|Nothing)'
done
SCRIPT
where_v1 lab-nas
where_v1 lab-minio
where_v1 lab-sftp
on "$m2" <<'SCRIPT'
set -euo pipefail
for storage in lab-nas lab-minio lab-sftp; do
    gluono storage purge $storage --yes | tail -n 2
done
SCRIPT
where_v1 lab-nas
where_v1 lab-minio
where_v1 lab-sftp
on "$m1" <<SCRIPT
echo "empty folders of the directory: \$(find $NAS -type d -empty | wc -l)"
SCRIPT
echo "empty folders of the sftp storage: $(docker exec "$p-sftp" find /srv/gluono -mindepth 1 -type d -empty | wc -l)"

step "clone: every file of the tip on m2"
for storage in lab-nas lab-minio lab-sftp; do
    on "$m2" <<SCRIPT
set -euo pipefail
/lab/clone_check.sh lab/t-$storage
SCRIPT
done

step "lab: every case passed"

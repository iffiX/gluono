#!/usr/bin/env bash
# The clean suite: real git and git-lfs push through `gluono serve` on m1,
# then a clean, its list, the list of the trash and its emptying through the
# built program, and a clone on m2 that checks every file of the tip. One
# repository is on the lab's MinIO and one on a directory both machines
# mount.
#
#   clean_check.sh <NNN> <old|new>     build, bring the lab up, run, take it down
#
# The cases, each printed under its own heading:
#
#   push          three versions of data.bin and one of keep.bin, pushed
#   too recent    `gluono repo lfs clean --dry-run` right after the push
#   clean         the directory's objects set 8 days back, then `gluono repo
#                 lfs clean --yes`: the plan by file and by version, the move
#   trash         the obsolete objects in MinIO copied into its trash by the
#                 lab, as the clean of another machine leaves them
#   purge         `gluono storage purge --dry-run`, then `--yes`, for each
#                 storage: the list, the deletion, the folders left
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
gluono install --yes > /dev/null
mkdir -p $NAS
printf '%s\n' "$LAB_KEY_SECRET" | gluono storage add --yes --kind s3 --provider minio \
    --endpoint http://minio:9000 --bucket gluono --access-key-id "$LAB_KEY_ID" --name lab-minio
gluono storage add --yes --kind directory --path $NAS --name lab-nas
echo "\$(hostname): git \$(git --version | cut -d' ' -f3), \$(git lfs version | cut -d' ' -f1)"
SCRIPT
    wait_for_service "$machine"
done
on "$m1" <<SCRIPT
echo "after storage add, the directory holds: [\$(ls -A $NAS | tr '\n' ' ')]"
SCRIPT

step "push: three versions of data.bin and one of keep.bin, to each storage"
on "$m1" <<SCRIPT
set -euo pipefail
for storage in lab-nas lab-minio; do
    repo="t-\$storage"
    rm -rf /srv/git/lab/\$repo.git ~/work/\$repo ~/work/\$repo.oids
    mkdir -p /srv/git/lab ~/work
    git init -q --bare /srv/git/lab/\$repo.git
    git init -q ~/work/\$repo
    cd ~/work/\$repo
    printf '[lfs]\n\turl = $SERVICE/s/%s/lab/%s\n' "\$storage" "\$repo" > .lfsconfig
    echo '*.bin filter=lfs diff=lfs merge=lfs -text' > .gitattributes
    head -c 1048576 /dev/urandom > keep.bin
    for version in 1 2 3; do
        head -c 1048576 /dev/urandom > data.bin
        sha256sum data.bin | cut -d' ' -f1 >> ~/work/\$repo.oids
        [ \$version -lt 3 ] || sha256sum ./*.bin > SHA256SUMS
        git add -A
        git commit -q -m "Version \$version."
    done
    git remote add origin https://github.com/lab/\$repo.git
    git push -q -u origin main 2>&1 | tail -n 2
    echo "\$repo: pushed \$(git rev-list --count HEAD) commits"
done
SCRIPT

step "too recent: a clean right after the push"
on "$m1" <<'SCRIPT'
set -euo pipefail
cd ~/work/t-lab-nas
gluono repo lfs clean --dry-run
SCRIPT

step "clean: the directory's objects set 8 days back, then a clean of t-lab-nas"
on "$m1" <<SCRIPT
set -euo pipefail
find $NAS/lab/t-lab-nas -type f -exec touch -d '8 days ago' {} +
cd ~/work/t-lab-nas
gluono repo lfs clean --yes
echo "commits of version 2 and 1: \$(git log --skip=1 --format=%H | cut -c1-10 | tr '\n' ' ')"
echo "trash of the directory: \$(ls $NAS/_gluono/trash/lab/t-lab-nas | cut -c1-12 | tr '\n' ' ')"
echo "folders of the directory: \$(cd $NAS && find . -mindepth 1 -type d | sort | tr '\n' ' ')"
echo "folders named _trash: \$(find $NAS -name _trash | wc -l)"
echo "empty folders after the clean: \$(find $NAS -type d -empty | wc -l)"
SCRIPT

step "trash: the obsolete objects of t-lab-minio moved into MinIO's trash by the lab"
for oid in $(docker exec "$m1" head -n 2 /home/user/work/t-lab-minio.oids); do
    key="lab/t-lab-minio/${oid:0:2}/${oid:2:2}/$oid"
    s3 -o /tmp/object "http://127.0.0.1:9000/gluono/$key"
    s3 -X PUT --data-binary @/tmp/object "http://127.0.0.1:9000/gluono/_gluono/trash/lab/t-lab-minio/$oid" >/dev/null
    s3 -X DELETE "http://127.0.0.1:9000/gluono/$key"
    echo "trashed ${oid:0:12}"
done
docker exec "$p-minio" rm -f /tmp/object

step "purge: the list, then the deletion, on each storage"
on "$m1" <<SCRIPT
set -euo pipefail
config=~/.config/gluono/config.json
sed -i 's|"repositories": \[\]|"repositories": [{"host": "github.com", "name": "lab/t-lab-nas", "folder": "/home/user/work/t-lab-nas"}, {"host": "github.com", "name": "lab/t-lab-minio", "folder": "/home/user/work/t-lab-minio"}]|' \$config
echo "local folders recorded: \$(grep -c '"folder"' \$config)"
for storage in lab-nas lab-minio; do
    echo "-- \$storage"
    gluono storage purge \$storage --dry-run
    gluono storage purge \$storage --yes
    gluono storage purge \$storage --yes
    gluono storage show \$storage | grep -E '^(Repository|In use|Obsolete|Trash)'
done
echo "the directory holds: [\$(ls -A $NAS | tr '\n' ' ')]"
echo "empty folders after the purge: \$(find $NAS -type d -empty | wc -l)"
SCRIPT
echo "MinIO's keys under _gluono/: $(s3 "http://127.0.0.1:9000/gluono?list-type=2&prefix=_gluono/" | grep -o '<Key>' | wc -l)"

step "clone: every file of the tip on m2"
for storage in lab-nas lab-minio; do
    on "$m2" <<SCRIPT
set -euo pipefail
/lab/clone_check.sh lab/t-$storage
SCRIPT
done

step "lab: every case passed"

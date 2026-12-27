#!/usr/bin/env bash
# The export suite: m1 exports its site and its MinIO storage, m2 imports the
# text and clones with the large files, and the `age` program reads and
# writes the format.
#
#   export_check.sh <NNN> <old|new>     build, bring the lab up, run, take it down
#
# It builds the release program on this machine, builds the lab's images and
# starts the lab of round NNN and variant, every container on CPUs 2-7 and
# 10-15. The cases, each printed under its own heading:
#
#   export       on m1: the site github.com of account lab with the token
#                lab-token-013, the storage lab-minio, a repository pushed
#                with `repo lfs set --push`, then `gluono settings export --output`
#   age reads    on m1, with the package age: `age -d` opens the export with
#                the passphrase, and the payload is Gluono's
#   age writes   on m1: `age -p -a` encrypts that payload again
#   import       on m2: `gluono init`, `gluono settings import` of m1's export, the
#                service, `repo clone` and the sha256 of each large file;
#                git's helper line and token for github.com
#   import age   on m2, under another home: `gluono init`, `gluono settings import`
#                of the file age wrote, and the same sites and storages as the first import
#   site remove  on m2: `gluono repo site remove`, then git reads no helper for
#                github.com, the service's helper stays, and the person's
#                file is unchanged
#
# git reaches https://github.com/lab/<repo>.git at file:///srv/git/<repo>.git
# through an `insteadOf` of the person's own, which stands in for GitHub. The
# passphrase is Lab-Export-2026. The lab is taken down when the suite ends.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECKOUT="$(cd "$HERE/../.." && pwd)"
cpus=()
[[ -z "${GLUONO_LAB_CPUSET:-}" ]] || cpus=(--cpuset-cpus "$GLUONO_LAB_CPUSET")
REPO=lab-export
PASSPHRASE=Lab-Export-2026
TOKEN=lab-token-013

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
    grep -q ' start 127.0.0.1:' /home/user/.local/state/gluono/service.log 2>/dev/null && exit 0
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

step "build the release program and the lab's images"
(cd "$CHECKOUT" && cargo build -q -p gluono --release)
program="${CARGO_TARGET_DIR:-$CHECKOUT/target}/release/gluono"
if ! docker image inspect "glu${round}-machine:${variant}" >/dev/null 2>&1; then
    docker build -q "${cpus[@]}" -f "$HERE/machine.Dockerfile" \
        --build-arg "VARIANT=${variant}" -t "glu${round}-machine:${variant}" "$HERE" >/dev/null
fi
if ! docker image inspect "glu${round}-minio:lab" >/dev/null 2>&1; then
    docker build -q "${cpus[@]}" -f "$HERE/minio.Dockerfile" \
        -t "glu${round}-minio:lab" "$HERE" >/dev/null
fi

step "lab up"
trap finish EXIT
"$HERE/lab.sh" up "$round" "$variant"
[[ ${#cpus[@]} -eq 0 ]] || docker update "${cpus[@]}" "$p-minio" "$m1" "$m2" >/dev/null
for machine in "$m1" "$m2"; do
    docker cp "$program" "$machine:/usr/local/bin/gluono"
    on "$machine" <<'SCRIPT'
set -euo pipefail
git config --global user.name "Lab User"
git config --global user.email "user@lab.invalid"
git config --global init.defaultBranch main
git config --global url."file:///srv/git/".insteadOf https://github.com/lab/
SCRIPT
done
on "$m1" <<<"git --version; git lfs version; gluono --version"

step "export: site, storage and a pushed repository on m1"
on "$m1" <<SCRIPT
set -euo pipefail
sh /lab/configure_push.sh site > /dev/null
gluono init --yes > /dev/null
sed -i 's/"sites": \[\]/"sites": [{ "host": "github.com", "account": "lab", "token": "$TOKEN" }]/' \
    ~/.config/gluono/secrets.json
printf '12345678\n' | gluono storage add --yes --kind s3 --provider minio \
    --endpoint http://minio:9000 --bucket gluono --access-key-id gluono --name lab-minio
SCRIPT
wait_for_service "$m1"
on "$m1" <<SCRIPT
set -euo pipefail
sh /lab/configure_push.sh run lab-minio $REPO 1 5 2>&1 | grep -v '^To \|^ \* \|^branch\|Uploading\|^$'
started="\$(date +%s%N)"
printf '%s\n' "$PASSPHRASE" | gluono settings export --output /srv/git/m1.age
echo "export took \$(( (\$(date +%s%N) - started) / 1000000 )) ms"
head -1 /srv/git/m1.age
stat -c '%a %n' /srv/git/m1.age
SCRIPT

step "age reads: age -d opens the export on m1"
docker exec -u root "$m1" sh -c \
    'apt-get update -qq >/dev/null && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq age >/dev/null'
on "$m1" <<SCRIPT
set -euo pipefail
age --version
printf '%s\n' "$PASSPHRASE" | script -qec "age -d -o /tmp/payload.json /srv/git/m1.age" /dev/null > /dev/null
failed=0
check() {
    if [ "\$2" = "\$3" ]; then echo "PASS \$1"; else echo "FAIL \$1: expected [\$3], got [\$2]"; failed=1; fi
}
check "format" "\$(grep -c '"format":"gluono-export","gluono":"[0-9][0-9.]*"' /tmp/payload.json)" "1"
check "token" "\$(grep -c '"token":"$TOKEN"' /tmp/payload.json)" "1"
check "storage" "\$(grep -o '"name":"lab-minio"' /tmp/payload.json | head -1)" '"name":"lab-minio"'
check "no machine key" "\$(grep -c machine_key /tmp/payload.json || true)" "0"
exit "\$failed"
SCRIPT

step "age writes: age -p -a encrypts the payload on m1"
on "$m1" <<SCRIPT
set -euo pipefail
printf '%s\n%s\n' "$PASSPHRASE" "$PASSPHRASE" \
    | script -qec "age -p -a -o /srv/git/byage.age /tmp/payload.json" /dev/null > /dev/null
head -1 /srv/git/byage.age
SCRIPT

step "import: install, import, service and repo clone on m2"
on "$m2" <<SCRIPT
set -euo pipefail
gluono init --yes > /dev/null
started="\$(date +%s%N)"
printf '%s\n' "$PASSPHRASE" | gluono settings import /srv/git/m1.age --yes
echo "import took \$(( (\$(date +%s%N) - started) / 1000000 )) ms"
SCRIPT
wait_for_service "$m2"
on "$m2" <<SCRIPT
set -euo pipefail
mkdir -p ~/work
started="\$(date +%s)"
gluono repo clone lab/$REPO --into ~/work --yes
echo "clone took \$(( \$(date +%s) - started )) s"
cd ~/work/$REPO
sha256sum -c SHA256SUMS
failed=0
check() {
    if [ "\$2" = "\$3" ]; then echo "PASS \$1"; else echo "FAIL \$1: expected [\$3], got [\$2]"; failed=1; fi
}
check "no pointer left" "\$(grep -l '^version https://git-lfs' ./*.bin | wc -l)" "0"
check "helper for github.com" \
    "\$(git config --global --includes --get-all credential.https://github.com.helper | tail -1 | sed 's/.* //')" \
    "credential"
check "token for github.com" \
    "\$(printf 'protocol=https\nhost=github.com\n\n' | gluono credential get | grep password)" \
    "password=$TOKEN"
exit "\$failed"
SCRIPT
on "$m2" <<<"gluono repo site list; gluono storage list"

step "import age: the file age wrote, under another home on m2"
on "$m2" <<SCRIPT
set -euo pipefail
mkdir -p /tmp/other
HOME=/tmp/other gluono init --yes > /dev/null
printf '%s\n' "$PASSPHRASE" | HOME=/tmp/other gluono settings import /srv/git/byage.age --yes
failed=0
check() {
    if [ "\$2" = "\$3" ]; then echo "PASS \$1"; else echo "FAIL \$1: expected [\$3], got [\$2]"; failed=1; fi
}
check "same sites" "\$(HOME=/tmp/other gluono repo site list)" "\$(gluono repo site list)"
check "same storages" "\$(HOME=/tmp/other gluono storage list)" "\$(gluono storage list)"
exit "\$failed"
SCRIPT

step "site remove: git reads the rewritten file of Gluono's alone on m2"
on "$m2" <<'SCRIPT'
set -euo pipefail
person="$(sha256sum ~/.gitconfig)"
gluono repo site remove github.com --yes > /dev/null
failed=0
check() {
    if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: expected [$3], got [$2]"; failed=1; fi
}
check "no helper for github.com" \
    "$(git config --global --includes --get-all credential.https://github.com.helper | grep -c credential || true)" "0"
check "service helper kept" \
    "$(git config --global --includes --get-all credential.http://127.0.0.1:23245.helper | tail -1 | sed 's/.* //')" \
    "credential"
check "person's file unchanged" "$(sha256sum ~/.gitconfig)" "$person"
exit "$failed"
SCRIPT

step "service logs: batch requests, and no token or key"
for machine in "$m1" "$m2"; do
    echo "$machine: $(on "$machine" <<<"grep -c batch /home/user/.local/state/gluono/service.log || true") batch lines," \
        "$(on "$machine" <<<"grep -c -e $TOKEN -e 12345678 -e $PASSPHRASE /home/user/.local/state/gluono/service.log || true") secret lines"
done

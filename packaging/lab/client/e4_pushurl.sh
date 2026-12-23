#!/bin/sh
# E4: does `lfs.pushurl` in .lfsconfig take effect, uploads through it and
# downloads through `lfs.url`?
#
#   e4_pushurl.sh <download-service> <upload-service>
#   e4_pushurl.sh http://127.0.0.1:47331 http://127.0.0.1:47321
#
# Makes repository e4 with both keys in .lfsconfig, plus one key git-lfs keeps
# off its safe list (lfs.customtransfer.lab.path) as a control for the
# warning, pushes it, clones it again on this machine, and prints the
# endpoints `git lfs env` reports and every warning git-lfs printed. Count
# the requests each service received on its side.
set -eu
down="${1:?usage: e4_pushurl.sh <download-service> <upload-service>}"
up="${2:?usage: e4_pushurl.sh <download-service> <upload-service>}"
work="$HOME/work/e4"
remote=/srv/git/e4.git
rm -rf "$work" "$remote" "$HOME/clones/e4"
git init -q --bare "$remote"
git init -q "$work"
cd "$work"
{
    printf '[lfs]\n'
    printf '\turl = %s/s/lab/lab/e4\n' "$down"
    printf '\tpushurl = %s/s/lab/lab/e4\n' "$up"
    printf '[lfs "customtransfer.lab"]\n\tpath = /bin/false\n'
} > .lfsconfig
echo '*.bin filter=lfs diff=lfs merge=lfs -text' > .gitattributes
head -c 1048576 /dev/urandom > file1.bin
sha256sum ./*.bin > SHA256SUMS
git add -A
git commit -q -m "Add a large file."
git remote add origin "file://$remote"
echo "--- git lfs env"
git lfs env 2>&1 | grep -iE 'endpoint|warning|unsafe|ignored' || true
echo "--- push"
git push -q -u origin main 2>&1
echo "--- clone"
git clone -q "file://$remote" "$HOME/clones/e4" 2>&1
cd "$HOME/clones/e4"
sha256sum -c --quiet SHA256SUMS && echo "clone: files match"

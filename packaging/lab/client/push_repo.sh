#!/bin/sh
# Makes a repository whose .lfsconfig points at a service, tracks *.bin,
# commits random large files with their sha256 list, and pushes it to the
# lab's shared remote file:///srv/git/<repo>.git.
#
#   push_repo.sh <service> <storage> <repo> <size-MB>...
#   push_repo.sh http://127.0.0.1:47321 lab e1 1 5
#
# The prefix is lab/<repo>. The remote is made new; an old one is replaced.
set -eu
service="${1:?usage: push_repo.sh <service> <storage> <repo> <size-MB>...}"
storage="${2:?}"
repo="${3:?}"
shift 3
[ $# -gt 0 ] || { echo "push_repo.sh: name at least one size" >&2; exit 2; }

work="$HOME/work/$repo"
remote="/srv/git/$repo.git"
rm -rf "$work" "$remote"
git init -q --bare "$remote"
git init -q "$work"
cd "$work"
printf '[lfs]\n\turl = %s/s/%s/lab/%s\n' "$service" "$storage" "$repo" > .lfsconfig
echo '*.bin filter=lfs diff=lfs merge=lfs -text' > .gitattributes
n=0
for size in "$@"; do
    n=$((n + 1))
    head -c "$((size * 1024 * 1024))" /dev/urandom > "file$n.bin"
done
sha256sum ./*.bin > SHA256SUMS
git add .lfsconfig .gitattributes SHA256SUMS ./*.bin
git commit -q -m "Add large files."
git remote add origin "file://$remote"
git push -u origin main

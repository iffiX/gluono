#!/bin/sh
# Clones file:///srv/git/<repo>.git and checks every large file against the
# sha256 list committed beside it, and that none is left as a pointer.
#
#   clone_check.sh <repo>
#
# Prints "clone_check: <n> files match" and exits 0 when all match.
set -eu
repo="${1:?usage: clone_check.sh <repo>}"
dest="$HOME/clones/$repo"
rm -rf "$dest"
git clone -q "file:///srv/git/$repo.git" "$dest"
cd "$dest"
if grep -l '^version https://git-lfs' ./*.bin >/dev/null 2>&1; then
    echo "clone_check: a pointer was left in the working tree" >&2
    exit 1
fi
sha256sum -c --quiet SHA256SUMS
echo "clone_check: $(wc -l < SHA256SUMS) files match"

#!/bin/sh
# E8: do the commands that list "in use" and "obsolete" LFS objects match a
# count by hand?
#
#   e8_sets.sh [commits]          e8_sets.sh 2000
#
# Needs no service: pushes skip the LFS upload (--no-verify), since the sets
# come from history alone. Work file 3.9: in use is what any branch tip or any
# tag reaches; obsolete is what only older commits reach. Remote-tracking
# branches count as branches, and the sets are taken after
# `git fetch --all --tags`.
#
# Part 1 builds this history, each object named by its content:
#
#   C1  model.bin=A1  tex.bin=T1  old.bin=D1  notes.dat (plain, not LFS)
#   C2  model.bin=A2, old.bin deleted              tag v1 (lightweight)
#       feature: model.bin=AF, feat.bin=F1         tag feat-v1 (annotated),
#                                                  branch then deleted
#   C3  model.bin=A3
#   C4  tex.bin renamed to textures/tex.bin (T1)
#   C5  *.dat tracked, `git add --renormalize .`: notes.dat=N1
#   dev (from C5): model.bin=AD
#   origin/remote-only, pushed from a second clone: only.bin=R1, then R2
#
# By hand: in use A2 A3 AD AF F1 N1 R2 T1, obsolete A1 D1 R1.
#
# Part 2 times both methods on a history of <commits> commits (default 2000)
# over 10 LFS files, with 20 tags and 5 branches, built by `git fast-import`.
set -u
commits="${1:-2000}"
root="$HOME/e8"
remote=/srv/git/e8.git
rm -rf "$root" "$remote"
mkdir -p "$root"
names="$root/names"
: > "$names"

# --- the two methods ----------------------------------------------------------

# Reads `git cat-file --batch` output, prints the oid of every LFS pointer.
# Plain regular expressions only: mawk, Ubuntu 22.04's awk, has no {n,m}.
pointer_oids() {
    awk '
        /^[0-9a-f]+ blob [0-9]+$/ { first = 1; ptr = 0; next }
        first { ptr = ($0 == "version https://git-lfs.github.com/spec/v1"); first = 0; next }
        ptr && /^oid sha256:[0-9a-f]+$/ && length($0) == 75 { print substr($0, 12) }
    '
}

# Blob ids on stdin, small enough to be a pointer, to their LFS oids.
blobs_to_oids() {
    git cat-file --batch-check='%(objectname) %(objecttype) %(objectsize)' \
        | awk '$2 == "blob" && $3 < 1024 { print $1 }' \
        | git cat-file --batch | pointer_oids | sort -u
}

# Pure git: the trees of every branch, remote branch and tag.
git_in_use() {
    git for-each-ref --format='%(objectname)' refs/heads refs/remotes refs/tags \
        | while read -r ref; do git ls-tree -r "$ref"; done \
        | awk '$2 == "blob" { print $3 }' | sort -u | blobs_to_oids
}

# Pure git: every blob any ref's history reaches.
git_all() {
    git rev-list --objects --all | cut -d' ' -f1 | blobs_to_oids
}

# git-lfs: ls-files of each ref's tree, and ls-files --all for the history.
lfs_in_use() {
    git for-each-ref --format='%(refname)' refs/heads refs/remotes refs/tags \
        | while read -r ref; do git lfs ls-files --long "$ref"; done \
        | awk '{ print $1 }' | sort -u
}

lfs_all() {
    git lfs ls-files --all --long | awk '{ print $1 }' | sort -u
}

# --- part 1 -------------------------------------------------------------------

# Writes content to a file and records the object's name for the report.
put() {
    printf '%s\n' "$2" > "$1"
    echo "$(printf '%s\n' "$2" | sha256sum | cut -c1-64) $3" >> "$names"
}

name_of() {
    while read -r oid; do
        grep "^$oid " "$names" | cut -d' ' -f2 | head -n 1 | grep . || echo "?${oid}"
    done | sort | tr '\n' ' '
}

compare() {
    label="$1" got="$2" want="$3"
    if [ "$got" = "$want" ]; then
        echo "  $label: $got PASS"
    else
        echo "  $label: $got FAIL (by hand: $want)"
    fi
}

echo "=== part 1: the hand-counted history"
git init -q --bare "$remote"
work="$root/work"
git init -q "$work"
cd "$work" || exit 1
printf '[lfs]\n\turl = http://127.0.0.1:23245/s/lab/lab/e8\n' > .lfsconfig
echo '*.bin filter=lfs diff=lfs merge=lfs -text' > .gitattributes
put model.bin "model 1" A1
put tex.bin "texture 1" T1
put old.bin "old 1" D1
echo "plain notes" > notes.dat
git add -A && git commit -q -m C1
put model.bin "model 2" A2
git rm -q old.bin
git add -A && git commit -q -m C2
git tag v1
git checkout -q -b feature
put model.bin "model feature" AF
put feat.bin "feature 1" F1
git add -A && git commit -q -m F1
git tag -a feat-v1 -m "Feature one."
git checkout -q main
git branch -q -D feature
put model.bin "model 3" A3
git add -A && git commit -q -m C3
mkdir textures && git mv tex.bin textures/tex.bin && git commit -q -m C4
echo '*.dat filter=lfs diff=lfs merge=lfs -text' >> .gitattributes
git add --renormalize . && git add .gitattributes && git commit -q -m C5
echo "$(sha256sum notes.dat | cut -c1-64) N1" >> "$names"
git checkout -q -b dev
put model.bin "model dev" AD
git add -A && git commit -q -m D1
git checkout -q main
git remote add origin "file://$remote"
git push -q --no-verify origin main dev --tags

other="$root/other"
git clone -q --no-checkout "file://$remote" "$other" 2>/dev/null
(
    cd "$other" || exit 1
    GIT_LFS_SKIP_SMUDGE=1 git checkout -q main
    git checkout -q -b remote-only
    put only.bin "only 1" R1
    git add -A && git commit -q -m R1
    put only.bin "only 2" R2
    git add -A && git commit -q -m R2
    git push -q --no-verify origin remote-only
)
git fetch -q --all --tags
git branch -a | sed 's/^/  /'

want_use="A2 A3 AD AF F1 N1 R2 T1 "
want_obs="A1 D1 R1 "
git_use="$(git_in_use)"
git_obs="$(git_all | grep -vxF "$git_use")"
compare "git in use" "$(echo "$git_use" | name_of)" "$want_use"
compare "git obsolete" "$(echo "$git_obs" | name_of)" "$want_obs"
lfs_use="$(lfs_in_use 2>&1)"
lfs_obs="$(lfs_all 2>&1 | grep -vxF "$lfs_use")"
compare "git-lfs in use" "$(echo "$lfs_use" | name_of)" "$want_use"
compare "git-lfs obsolete" "$(echo "$lfs_obs" | name_of)" "$want_obs"

# --- part 2 -------------------------------------------------------------------

echo "=== part 2: $commits commits"
big="$root/big"
git init -q "$big"
cd "$big" || exit 1
{
    i=1
    while [ "$i" -le "$commits" ]; do
        file=$((i % 10))
        oid="$(printf 'object %s\n' "$i" | sha256sum | cut -c1-64)"
        pointer="$(printf 'version https://git-lfs.github.com/spec/v1\noid sha256:%s\nsize %s\n' "$oid" "$i")"
        echo "commit refs/heads/main"
        echo "committer Lab User <user@lab.invalid> $((1700000000 + i)) +0000"
        message="c$i"
        echo "data $((${#message} + 1))"
        echo "$message"
        if [ "$i" -eq 1 ]; then
            echo "M 100644 inline .gitattributes"
            echo "data 42"
            echo '*.bin filter=lfs diff=lfs merge=lfs -text'
        fi
        echo "M 100644 inline file$file.bin"
        echo "data $((${#pointer} + 1))"
        echo "$pointer"
        if [ $((i % 100)) -eq 0 ]; then
            echo "reset refs/tags/t$i"
            echo "from refs/heads/main"
        fi
        if [ $((i % 400)) -eq 0 ]; then
            echo "reset refs/heads/b$i"
            echo "from refs/heads/main"
        fi
        i=$((i + 1))
    done
} | git fast-import --quiet
echo "  refs: $(git for-each-ref | wc -l), commits: $(git rev-list --count --all)"

timed() {
    start="$(date +%s%N)"
    count="$("$@" | wc -l)"
    end="$(date +%s%N)"
    echo "  $1: $count oids in $(((end - start) / 1000000)) ms"
}
timed git_in_use
timed git_all
timed lfs_in_use
timed lfs_all

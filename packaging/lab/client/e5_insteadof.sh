#!/bin/sh
# E5: with GitHub's SSH addresses rewritten to HTTPS (`url.<base>.insteadOf`),
# do a submodule's SSH address and git-lfs's own requests go over HTTPS?
#
#   e5_insteadof.sh [lfs-repo] [plain-repo]
#   e5_insteadof.sh jldec/lfs-test octocat/Hello-World
#
# Needs configure_git.sh to have run, and the internet. The machine has no SSH
# key, so any SSH attempt fails loudly. Three cases:
#
#   lfs        clone git@github.com:<lfs-repo>.git, print git-lfs's endpoint,
#              the transports the trace shows, and whether the LFS files
#              arrived as content
#   submodule  a superproject whose .gitmodules holds the SSH addresses
#              git@github.com:<plain-repo>.git and
#              ssh://git@github.com/<lfs-repo>.git, cloned with
#              --recurse-submodules
#   control    the lfs case again with the insteadOf lines left out
set -u
lfs_repo="${1:-jldec/lfs-test}"
plain_repo="${2:-octocat/Hello-World}"
dir="$HOME/e5"
rm -rf "$dir" /srv/git/e5super.git
mkdir -p "$dir"
export GIT_TERMINAL_PROMPT=0
export GIT_SSH_COMMAND="ssh -o BatchMode=yes"

transports() {
    echo "ssh runs:          $(grep -cE '(run_command|exec): .*BatchMode=yes' "$1")"
    echo "remote-https runs: $(grep -cE 'run_command: .*git-remote-https|run_command: .*remote-https' "$1")"
    grep -oE '(POST|GET) https://[^ ]*' "$1" | sed 's/[?].*//' | sort | uniq -c | head -n 6
}

lfs_files_real() {
    for f in $(git -C "$1" lfs ls-files -n); do
        if head -c 100 "$1/$f" | grep -q '^version https://git-lfs'; then
            echo "pointer left: $f"
        else
            echo "content: $f ($(wc -c < "$1/$f") bytes)"
        fi
    done
}

echo "=== lfs: git clone git@github.com:$lfs_repo.git"
GIT_TRACE=1 GIT_CURL_VERBOSE=1 git clone "git@github.com:$lfs_repo.git" "$dir/lfs" \
    >"$dir/lfs.trace" 2>&1
echo "exit $?"
git -C "$dir/lfs" remote get-url origin
git -C "$dir/lfs" lfs env 2>/dev/null | grep -E '^Endpoint'
transports "$dir/lfs.trace"
lfs_files_real "$dir/lfs"

echo "=== submodule: SSH addresses in .gitmodules"
super="$dir/super-src"
git init -q "$super"
git -C "$super" submodule --quiet add "https://github.com/$plain_repo.git" plain
git -C "$super" submodule --quiet add "https://github.com/$lfs_repo.git" lfs
git -C "$super" config -f .gitmodules submodule.plain.url "git@github.com:$plain_repo.git"
git -C "$super" config -f .gitmodules submodule.lfs.url "ssh://git@github.com/$lfs_repo.git"
git -C "$super" commit -q -am "Add two submodules by their SSH addresses."
cat "$super/.gitmodules"
git init -q --bare /srv/git/e5super.git
git -C "$super" push -q /srv/git/e5super.git HEAD:main
GIT_TRACE=1 git clone --recurse-submodules file:///srv/git/e5super.git "$dir/super" \
    >"$dir/super.trace" 2>&1
echo "exit $?"
git -C "$dir/super" submodule status
git -C "$dir/super" config --get-regexp 'submodule\..*\.url'
transports "$dir/super.trace"
lfs_files_real "$dir/super/lfs"

echo "=== control: the same clone with the insteadOf lines left out"
control="$dir/control.gitconfig"
cp "${GIT_CONFIG_GLOBAL:-$HOME/.gitconfig}" "$control"
git config -f "$control" --remove-section url.https://github.com/
GIT_TRACE=1 GIT_CONFIG_GLOBAL="$control" git clone "git@github.com:$lfs_repo.git" \
    "$dir/control" >"$dir/control.trace" 2>&1
echo "exit $?"
transports "$dir/control.trace"
grep -v 'trace:' "$dir/control.trace" | head -n 3

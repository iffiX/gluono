#!/bin/sh
# The client half of configuring a repository's LFS against a running
# service: a repository commits large files the old way, then
# `gluono repo lfs set --push` commits .lfsconfig and .gitattributes, converts the
# files and pushes. It checks what each commit holds and that the person's
# other changes stay.
#
#   configure_push.sh site
#   configure_push.sh run <storage> <repo> <size-MB>...
#   configure_push.sh run lab r009 1 5
#
# `site` writes a config.json with the site github.com, account lab, and no
# token. It runs once on a new machine, before `gluono init --yes` and
# `gluono storage add`, and refuses a config.json that exists. The prefix
# comes from a remote that names a site's repository, so `run` needs it.
#
# `run` needs Gluono installed, its service running and the storage added.
# The remote origin names https://github.com/lab/<repo>.git and pushes to
# file:///srv/git/<repo>.git. The repository's prefix is lab/<repo>. After it,
# `clone_check.sh <repo>` on the other machine, with the same storage, checks
# every large file. It prints one PASS or FAIL line per check, and exits 1
# when a check failed.
set -eu
mode="${1:?usage: configure_push.sh site | run <storage> <repo> <size-MB>...}"

if [ "$mode" = site ]; then
    config="${XDG_CONFIG_HOME:-$HOME/.config}/gluono/config.json"
    if [ -e "$config" ]; then
        echo "configure_push.sh: $config exists" >&2
        exit 2
    fi
    mkdir -p "$(dirname "$config")"
    cat > "$config" <<'EOF'
{
  "gluono": "0.2.0",
  "sites": [{ "kind": "github", "host": "github.com", "account": "lab" }],
  "storages": [],
  "repositories": [],
  "appearance": { "language": "system", "theme": "system" },
  "is_start_at_login": false
}
EOF
    echo "configure_push.sh: wrote $config"
    exit 0
fi

[ "$mode" = run ] || { echo "configure_push.sh: unknown mode $mode" >&2; exit 2; }
storage="${2:?usage: configure_push.sh run <storage> <repo> <size-MB>...}"
repo="${3:?}"
shift 3
[ $# -gt 0 ] || { echo "configure_push.sh: name at least one size" >&2; exit 2; }

work="$HOME/work/$repo"
remote="/srv/git/$repo.git"
rm -rf "$work" "$remote"
git init -q --bare "$remote"
git init -q "$work"
cd "$work"
n=0
for size in "$@"; do
    n=$((n + 1))
    head -c "$((size * 1024 * 1024))" /dev/urandom > "file$n.bin"
done
sha256sum ./*.bin > SHA256SUMS
for name in a b c; do echo "$name" > "$name.txt"; done
git add -A
git commit -q -m "Add large files before LFS."
git remote add origin "https://github.com/lab/$repo.git"
git remote set-url --push origin "file://$remote"
git push -q -u origin main

echo "c staged" >> c.txt
git add c.txt
echo "b unstaged" >> b.txt
before="$(git status --porcelain=v1)"

started="$(date +%s)"
gluono repo lfs set --storage "$storage" --track '*.bin' --push --yes
echo "repo lfs set took $(( $(date +%s) - started )) s"

failed=0
check() {
    if [ "$2" = "$3" ]; then
        echo "PASS $1"
    else
        echo "FAIL $1: expected [$3], got [$2]"
        failed=1
    fi
}
bins="$(ls ./*.bin | sed 's|^\./||' | sort | tr '\n' ' ')"
check "first commit" "$(git show --name-only --format= HEAD~1 | sort | tr '\n' ' ')" \
    ".gitattributes .lfsconfig "
check "second commit" "$(git show --name-only --format= HEAD | sort | tr '\n' ' ')" "$bins"
check "status" "$(git status --porcelain=v1)" "$before"
check "pushed" "$(git --git-dir="$remote" rev-parse main)" "$(git rev-parse HEAD)"
check "lfsconfig" "$(git show HEAD:.lfsconfig | sed -n 's/^\turl = //p')" \
    "http://127.0.0.1:23245/s/$storage/lab/$repo"
for file in $bins; do
    check "pointer $file" "$(git cat-file -p "HEAD:$file" | head -c 23)" "version https://git-lfs"
done
exit "$failed"

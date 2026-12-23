#!/bin/sh
# E7: with other changes in the index and the working tree, does
# `git commit --only .lfsconfig .gitattributes` commit those two files alone?
#
#   e7_commit_only.sh
#
# Needs no service. Each case starts from a repository holding a.txt, b.txt
# and c.txt, stages a change to c.txt (the third file), leaves a change to
# b.txt unstaged (the fourth), writes the two files, and commits them with
# --only. A case prints the commit's paths, what is still staged and what is
# still modified, and PASS when they are the two files, c.txt and b.txt.
#
#   new-unadded   both files new and never added: git refuses the paths, so
#                 this case shows the refusal and is not checked
#   new-added     both files new, added with `git add` first
#   one-modified  .gitattributes committed earlier and changed, .lfsconfig new
#   user-change   .gitattributes holds an uncommitted line of the person's own
#   hooks         pre-commit and commit-msg hooks that log what they see
#   signed        commit.gpgsign with a throwaway SSH key (gpg.format ssh)
set -u
root="$HOME/e7"
rm -rf "$root"
mkdir -p "$root"
lfsconfig='[lfs]
	url = http://127.0.0.1:47321/s/lab/lab/e7'
attributes='*.bin filter=lfs diff=lfs merge=lfs -text'

start() {
    repo="$root/$1"
    git init -q "$repo"
    cd "$repo" || exit 1
    echo a > a.txt
    echo b > b.txt
    echo c > c.txt
    if [ "${2:-}" = with-attributes ]; then
        echo '*.psd filter=lfs diff=lfs merge=lfs -text' > .gitattributes
    fi
    git add -A
    git commit -q -m "Start."
    echo "c staged" >> c.txt
    git add c.txt
    echo "b unstaged" >> b.txt
}

write_two() {
    printf '%s\n' "$lfsconfig" > .lfsconfig
    printf '%s\n' "$attributes" >> .gitattributes
}

check() {
    committed="$(git show --name-only --format= HEAD | sort | tr '\n' ' ')"
    staged="$(git diff --cached --name-only | tr '\n' ' ')"
    modified="$(git diff --name-only | tr '\n' ' ')"
    echo "  commit holds: $committed"
    echo "  still staged: $staged"
    echo "  modified:     $modified"
    if [ "$committed" = ".gitattributes .lfsconfig " ] && [ "$staged" = "c.txt " ] \
        && [ "$modified" = "b.txt " ]; then
        echo "  PASS"
    else
        echo "  FAIL"
    fi
}

commit_two() {
    git commit -q --only -m "Store large files in storage lab." .lfsconfig .gitattributes 2>&1
    echo "  commit exit: $?"
}

echo "=== new-unadded"
start new-unadded
write_two
commit_two

echo "=== new-added"
start new-added
write_two
git add .lfsconfig .gitattributes
commit_two
check

echo "=== one-modified"
start one-modified with-attributes
write_two
git add .lfsconfig
commit_two
check
echo "  committed .gitattributes:"
git show HEAD:.gitattributes | sed 's/^/    /'

echo "=== user-change"
start user-change with-attributes
echo '*.wav filter=lfs diff=lfs merge=lfs -text' >> .gitattributes
write_two
git add .lfsconfig
commit_two
check
echo "  committed .gitattributes (the person's *.wav line rides along):"
git show HEAD:.gitattributes | sed 's/^/    /'

echo "=== hooks"
start hooks
cat > .git/hooks/pre-commit <<'EOF'
#!/bin/sh
echo "pre-commit ran; index it sees: $(git diff --cached --name-only | tr '\n' ' ')" >> "$HOME/e7/hooks.log"
EOF
cat > .git/hooks/commit-msg <<'EOF'
#!/bin/sh
echo "commit-msg ran: $(head -n 1 "$1")" >> "$HOME/e7/hooks.log"
EOF
chmod +x .git/hooks/pre-commit .git/hooks/commit-msg
write_two
git add .lfsconfig .gitattributes
commit_two
check
sed 's/^/  /' "$root/hooks.log"

echo "=== signed"
start signed
ssh-keygen -q -t ed25519 -N "" -C "lab" -f "$root/signing_key"
git config gpg.format ssh
git config user.signingkey "$root/signing_key.pub"
git config commit.gpgsign true
echo "user@lab.invalid $(cat "$root/signing_key.pub")" > "$root/allowed_signers"
git config gpg.ssh.allowedSignersFile "$root/allowed_signers"
write_two
git add .lfsconfig .gitattributes
commit_two
check
git verify-commit HEAD 2>&1 | sed 's/^/  /'

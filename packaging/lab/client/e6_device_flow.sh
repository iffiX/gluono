#!/bin/sh
# E6: GitHub's device sign-in, then git through a credential helper, then one
# refresh with no client secret.
#
#   GLUONO_CLIENT_ID=<client-id> e6_device_flow.sh <owner>/<private-repo>
#
# Run inside a lab machine, from the host:
#
#   packaging/lab/lab.sh exec 001 new m1 env GLUONO_CLIENT_ID=<client-id> \
#       /lab/e6_device_flow.sh <owner>/<private-repo>
#
# Steps:
#
#   0. Runs configure_git.sh, so github.com's credential helper is the lab's.
#   1. Asks GitHub for a device code with scope `repo`, prints the user code
#      and the address to enter it at.
#   2. Polls the token endpoint at the interval GitHub names, adding 5
#      seconds on `slow_down`, until a token, a refusal or the code expires.
#   3. Writes the access token to ~/.lab/github_token and the refresh token to
#      ~/.lab/github_refresh_token, both mode 600, and prints only the names
#      of the answer's fields, the granted scope and the two lifetimes.
#   4. Clones https://github.com/<owner>/<private-repo>.git through the lab's
#      credential helper, pushes one empty commit on a new branch
#      gluono-e6-<time>, and deletes that branch again.
#   5. Refreshes once (grant_type=refresh_token, no client secret), stores the
#      new pair the same way, runs one `git ls-remote` with the new token, and
#      prints the HTTP status GitHub gives the token from before the refresh.
#
# Scope `repo` is the least an OAuth app can ask for that clones and pushes a
# private repository: `public_repo` reaches public repositories alone, and
# OAuth apps have no scope narrower than `repo` for private contents.
#
# No token is printed. Every GitHub answer is read into a variable and only
# named fields leave it.
set -eu
repo="${1:?usage: GLUONO_CLIENT_ID=<client-id> e6_device_flow.sh <owner>/<repo>}"
client_id="${GLUONO_CLIENT_ID:?set GLUONO_CLIENT_ID}"
lab="$HOME/.lab"
token_file="$lab/github_token"
refresh_file="$lab/github_refresh_token"
mkdir -p "$lab"
umask 077
export GIT_TERMINAL_PROMPT=0

# The value of a string or number field of a one-line JSON object.
field() {
    printf '%s' "$1" | sed -n "s/.*\"$2\":\"\{0,1\}\([^\",}]*\).*/\1/p"
}

# The names of a one-line JSON object's fields, values left out.
field_names() {
    printf '%s' "$1" | grep -o '"[a-z_]*":' | tr -d '":' | tr '\n' ' '
}

# Writes an Authorization header for the token in a file to a mode 600 file,
# so the token never stands on a command line.
auth_header() {
    printf 'Authorization: Bearer %s\n' "$(cat "$1")" > "$lab/auth_header"
    echo "@$lab/auth_header"
}

# Writes the access and refresh tokens of a token answer to their files.
store_tokens() {
    field "$1" access_token > "$token_file"
    field "$1" refresh_token > "$refresh_file"
    chmod 600 "$token_file" "$refresh_file"
    echo "fields: $(field_names "$1")"
    echo "scope: $(field "$1" scope)"
    echo "expires_in: $(field "$1" expires_in)"
    echo "refresh_token_expires_in: $(field "$1" refresh_token_expires_in)"
    if [ ! -s "$refresh_file" ]; then
        echo "no refresh_token in the answer"
    fi
}

/lab/configure_git.sh http://127.0.0.1:23245

echo "=== 1. device code"
answer="$(curl -fsS -X POST -H 'Accept: application/json' \
    -d "client_id=$client_id" -d 'scope=repo' https://github.com/login/device/code)"
device_code="$(field "$answer" device_code)"
interval="$(field "$answer" interval)"
expires_in="$(field "$answer" expires_in)"
echo "Open $(field "$answer" verification_uri) and enter: $(field "$answer" user_code)"
echo "(the code is good for $expires_in s)"

echo "=== 2. polling every ${interval} s"
deadline=$(($(date +%s) + expires_in))
while :; do
    sleep "$interval"
    answer="$(curl -fsS -X POST -H 'Accept: application/json' \
        -d "client_id=$client_id" -d "device_code=$device_code" \
        -d 'grant_type=urn:ietf:params:oauth:grant-type:device_code' \
        https://github.com/login/oauth/access_token)"
    error="$(field "$answer" error)"
    case "$error" in
        "") break ;;
        authorization_pending) ;;
        slow_down) interval=$((interval + 5)); echo "slow_down: interval now $interval s" ;;
        *) echo "stopped: $error"; exit 1 ;;
    esac
    if [ "$(date +%s)" -ge "$deadline" ]; then
        echo "stopped: the device code expired"
        exit 1
    fi
done

echo "=== 3. token answer"
store_tokens "$answer"
login="$(curl -fsS -H "$(auth_header "$token_file")" \
    https://api.github.com/user | sed -n 's/.*"login": *"\([^"]*\)".*/\1/p' | head -n 1)"
echo "signed in as: $login"
export GITHUB_LOGIN="$login"

echo "=== 4. clone and push through the credential helper"
rm -f "$lab/credential.log"
work="$HOME/e6/repo"
rm -rf "$HOME/e6"
git clone -q "https://github.com/$repo.git" "$work"
echo "clone: exit 0, $(git -C "$work" rev-list --count HEAD) commits"
branch="gluono-e6-$(date +%Y%m%d%H%M%S)"
git -C "$work" checkout -q -b "$branch"
git -C "$work" commit -q --allow-empty -m "Test a push through the credential helper."
git -C "$work" push -q origin "$branch"
echo "push of $branch: exit 0"
git -C "$work" push -q origin --delete "$branch"
echo "delete of $branch: exit 0"
echo "credential helper calls:"
sort "$lab/credential.log" | uniq -c

echo "=== 5. refresh with no client secret"
cp "$token_file" "$lab/github_token.before_refresh"
answer="$(curl -sS -X POST -H 'Accept: application/json' \
    -d "client_id=$client_id" -d 'grant_type=refresh_token' \
    --data-urlencode "refresh_token@$refresh_file" \
    https://github.com/login/oauth/access_token)"
error="$(field "$answer" error)"
if [ -n "$error" ]; then
    echo "refresh refused: $error"
    exit 1
fi
store_tokens "$answer"
rm -f "$lab/credential.log"
git ls-remote "https://github.com/$repo.git" HEAD >/dev/null
echo "git ls-remote with the refreshed token: exit 0"
sort "$lab/credential.log" | uniq -c
old_status="$(curl -s -o /dev/null -w '%{http_code}' \
    -H "$(auth_header "$lab/github_token.before_refresh")" https://api.github.com/user)"
echo "the token from before the refresh, GET /user: HTTP $old_status"
rm -f "$lab/github_token.before_refresh" "$lab/auth_header"

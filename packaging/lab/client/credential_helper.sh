#!/bin/sh
# The lab's stand-in for `gluono credential`: git's credential helper protocol.
#
# Logs every call as one line to ~/.lab/credential.log: the operation, then
# the protocol, host and path git passed. Answers `get` with the machine key
# (~/.lab/machine_key, user `gluono`) for a loopback host, and with a GitHub
# token (~/.lab/github_token) for github.com. A secret goes to git on stdout
# and nowhere else.
set -eu
op="${1:-}"
mkdir -p "$HOME/.lab"
protocol="" host="" path=""
while IFS= read -r line && [ -n "$line" ]; do
    case "$line" in
        protocol=*) protocol="${line#protocol=}" ;;
        host=*) host="${line#host=}" ;;
        path=*) path="${line#path=}" ;;
    esac
done
echo "$op protocol=$protocol host=$host path=$path" >> "$HOME/.lab/credential.log"
[ "$op" = get ] || exit 0
case "$host" in
    127.0.0.1:*|localhost:*)
        if [ -f "$HOME/.lab/machine_key" ]; then
            echo "username=gluono"
            echo "password=$(cat "$HOME/.lab/machine_key")"
        fi
        ;;
    github.com)
        if [ -f "$HOME/.lab/github_token" ]; then
            echo "username=${GITHUB_LOGIN:-x-access-token}"
            echo "password=$(cat "$HOME/.lab/github_token")"
        fi
        ;;
esac

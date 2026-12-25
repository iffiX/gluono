#!/usr/bin/env bash
# Prints a release's notes: the message of the annotated tag, fetched from
# origin, since a checkout of a tag leaves a lightweight one in its place.
# Fails when the tag is not annotated or its message is empty.
#
#   release_notes.sh <tag>
set -euo pipefail

[[ $# -eq 1 ]] || { sed -n '2,6p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
tag="$1"
git fetch --quiet --force origin "+refs/tags/$tag:refs/tags/$tag"
if [[ "$(git cat-file -t "refs/tags/$tag")" != tag ]]; then
    echo "$tag is not an annotated tag" >&2
    exit 1
fi
notes="$(git for-each-ref --format='%(contents)' "refs/tags/$tag")"
if [[ -z "${notes//[[:space:]]/}" ]]; then
    echo "$tag has no message" >&2
    exit 1
fi
printf '%s\n' "$notes"

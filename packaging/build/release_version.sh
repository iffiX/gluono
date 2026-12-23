#!/bin/sh
# Prints the version of a release: the `version` of [workspace.package] in
# the workspace's Cargo.toml, the one place it is written.
#
#   release_version.sh
set -eu

manifest="$(cd "$(dirname "$0")/../.." && pwd)/Cargo.toml"
version=$(awk '
    /^\[workspace\.package\]/ { inside = 1; next }
    /^\[/ { inside = 0 }
    inside && /^version *=/ { sub(/^version *= *"/, ""); sub(/".*/, ""); print; exit }
' "$manifest")
[ -n "$version" ] || { echo "no version in [workspace.package] of $manifest" >&2; exit 1; }
echo "$version"

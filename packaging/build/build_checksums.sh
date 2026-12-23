#!/usr/bin/env bash
# Completes a release's files: copies the two install scripts beside the
# packages and writes SHA256SUMS, one line "<sha256>  <name>" for every
# other file of the directory, sorted by name.
#
#   build_checksums.sh <directory of the packages>
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
INSTALL="$(cd "$HERE/../install" && pwd)"

[[ $# -eq 1 && -d "$1" ]] || { sed -n '2,6p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
cd "$1"
cp "$INSTALL/install.sh" "$INSTALL/install.ps1" .
rm -f SHA256SUMS
find . -maxdepth 1 -type f ! -name 'SHA256SUMS*' -printf '%f\n' | LC_ALL=C sort |
    while IFS= read -r name; do
        sha256sum "$name"
    done > SHA256SUMS.new
mv SHA256SUMS.new SHA256SUMS
cat SHA256SUMS

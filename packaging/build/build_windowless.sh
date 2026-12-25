#!/usr/bin/env bash
# Links gluonow.exe beside gluono.exe on Windows, in Git for Windows' bash:
# the program gluono of the same source, linked for the Windows subsystem.
# The pair is named as python.exe and pythonw.exe are. gluono.exe is a
# console program, for a terminal, a script or a pipe, all of which hand it
# their standard handles; gluonow.exe opens no console, for the Run value
# and the window program. One executable cannot be both: a windowed one
# started with pipes and no console loses the pipes, and a console one
# started at a log on opens a window.
#
#   build_windowless.sh <directory of gluono.exe> [cargo arguments]...
#
# The cargo arguments are those gluono.exe was built with, such as
# --release --locked --target x86_64-pc-windows-msvc. gluono.exe is left as
# it was.
set -euo pipefail

[[ $# -ge 1 ]] || { sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }
directory="$1"
shift
console="$directory/gluono.exe"
windowless="$directory/gluonow.exe"
[[ -f "$console" ]] || { echo "There is no $console." >&2; exit 1; }
cp "$console" "$directory/gluono_console.exe"
cargo rustc "$@" -p gluono --bin gluono -- \
    -C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup
mv -f "$console" "$windowless"
mv -f "$directory/gluono_console.exe" "$console"
# The subsystem is the 16-bit field 68 bytes into the optional header, which
# follows the 4-byte signature and the 20-byte file header at e_lfanew.
header=$(od -An -tu4 -j60 -N4 "$windowless" | tr -d ' ')
subsystem=$(od -An -tu2 -j$((header + 92)) -N2 "$windowless" | tr -d ' ')
[[ "$subsystem" == 2 ]] || { echo "$windowless has the subsystem $subsystem, not 2." >&2; exit 1; }
echo "Linked $windowless for the Windows subsystem."

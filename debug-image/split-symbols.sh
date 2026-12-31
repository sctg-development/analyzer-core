#!/bin/sh
# Separates the debug symbols from programs, in place, and packs them beside.
#
#   sh split-symbols.sh <archive.tar.xz> <program>...
#
# The programs must be built with their debug information (CARGO_PROFILE_RELEASE_DEBUG=limited, CARGO_PROFILE_RELEASE_STRIP=none): this does
# not change their instructions. They leave this script without it, ready to be published, and stay identical in the normal and in the debug
# image. The archive explains a crash of the normal version, months later: it cannot be made again afterwards.
#
# OBJCOPY and READELF choose the tools, for programs of another processor.
set -eu
archive=${1:?archive to create}
shift
[ $# -gt 0 ] || { echo "no program given" >&2; exit 2; }
objcopy=${OBJCOPY:-objcopy}
readelf=${READELF:-readelf}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# One folder in the archive, with the name of the archive.
name=$(basename "$archive" .tar.xz)
mkdir "$work/$name"

for program in "$@"; do
    # The fingerprint that the linker writes in the program. gdb finds the symbols by it, so that a wrong version can never be used.
    id=$("$readelf" -n "$program" | sed -n 's/^ *Build ID: *\([0-9a-f]*\)$/\1/p')
    [ -n "$id" ] || { echo "$program has no build ID: link it with -Wl,--build-id" >&2; exit 1; }
    "$readelf" -S "$program" | grep -q '\.debug_info' || { echo "$program was built without debug information" >&2; exit 1; }
    # Two first characters, then the rest: the layout that gdb expects.
    rest=${id#??}
    folder="$work/$name/.build-id/${id%"$rest"}"
    mkdir -p "$folder"
    "$objcopy" --only-keep-debug --compress-debug-sections=zlib "$program" "$folder/$rest.debug"
    "$objcopy" --strip-all "$program"
    # For a person: which file belongs to which program.
    printf '%s  %s\n' "$id" "$(basename "$program")" >> "$work/$name/PROGRAMS.txt"
done
mkdir -p "$(dirname "$archive")"
tar -cJf "$archive" -C "$work" "$name"
ls -l "$archive"

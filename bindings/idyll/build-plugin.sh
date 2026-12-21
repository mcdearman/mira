#!/bin/sh
# Builds an Idyll plugin, with mira's bindings, into a library for this machine, as the engine
# builds a script (src/plugin/scripts.rs), for a plugin that is loaded as a library rather
# than kept built from its source.
#
#     bindings/idyll/build-plugin.sh <name> <Source.idl> <out folder>
#
# Needs Idyll (MIRA_IDYLL, else `idyll` on the path) and the Meadow runtimes it builds with.
# Puts lib<name>.so (.dylib, or <name>.dll on Windows) in the folder.
set -eu
name=$1
source=$2
out=$3
here=$(cd "$(dirname "$0")" && pwd)
# A package's name is a module's, so it begins with a capital.
title=$(printf '%s' "$name" | cut -c1 | tr '[:lower:]' '[:upper:]')$(printf '%s' "$name" | cut -c2-)
work="$out/idyll/$name"
mkdir -p "$work/Mira/src" "$work/$title/src" "$out"
cp "$here/Idyll.toml" "$work/Mira/"
cp "$here/src/Lib.idl" "$work/Mira/src/"
printf '[package]\nname = "%s"\nversion = "0.1.0"\n\n[dependencies]\nMira = { path = "../Mira" }\n' "$title" >"$work/$title/Idyll.toml"
cp "$source" "$work/$title/src/Main.idl"
"${MIRA_IDYLL:-idyll}" build --release "$work/$title"
case "$(uname -s)" in
    Darwin) prefix=lib; suffix=.dylib ;;
    MINGW* | MSYS* | CYGWIN*) prefix=; suffix=.dll ;;
    *) prefix=lib; suffix=.so ;;
esac
# Where Idyll put it: in link/bin, or where Silo built it, by the Idyll release; the newest.
made=$(find "$work/$title/target/release" -type f -name "$prefix$title$suffix" -exec ls -t {} + | head -n 1)
if [ -z "$made" ]; then
    echo "Idyll built no $prefix$title$suffix" >&2
    exit 1
fi
cp "$made" "$out/$prefix$name$suffix.writing"
mv "$out/$prefix$name$suffix.writing" "$out/$prefix$name$suffix"
echo "$out/$prefix$name$suffix"

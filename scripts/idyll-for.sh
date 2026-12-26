#!/bin/sh
# Builds an Idyll script, with mira's bindings, into a library for another system: a
# phone's, a .so for Android or a static .a for iOS, as the engine builds one for the
# machine it runs on (src/plugin/scripts.rs) and with the same package around it.
#
#     scripts/idyll-for.sh <Script.idl> <target, as aarch64-linux-android> <out folder>
#
# Idyll (MIRA_IDYLL, else `idyll` on the path) builds it with `--target` where it has that;
# an older Idyll builds it into Cut, and Meadow's Silo builds that for the other system
# (MIRA_MEADOW, else `meadow` on the path). The phone's runtime comes with Meadow, whose
# releases carry them; Idyll's own Silo is given it by `silo-runtime.sh`. Android needs the NDK
# (ANDROID_NDK_HOME or ANDROID_NDK_LATEST_HOME), iOS Xcode. Prints where the library was put.
set -e
script=$1
target=$2
out=$3
here=$(cd "$(dirname "$0")/.." && pwd)
stem=$(basename "$script" .idl)
# A package's name is a module's, so it begins with a capital.
title=$(printf '%s' "$stem" | cut -c1 | tr '[:lower:]' '[:upper:]')$(printf '%s' "$stem" | cut -c2-)
work=$(mktemp -d)
mkdir -p "$work/Mira/src" "$work/$title/src" "$out"
cp "$here/bindings/idyll/Idyll.toml" "$work/Mira/"
cp "$here/bindings/idyll/src/Lib.idl" "$work/Mira/src/"
printf '[package]\nname = "%s"\nversion = "0.1.0"\n\n[dependencies]\nMira = { path = "../Mira" }\n' "$title" >"$work/$title/Idyll.toml"
cp "$script" "$work/$title/src/Main.idl"
if [ -z "$ANDROID_NDK_HOME" ] && [ -n "$ANDROID_NDK_LATEST_HOME" ]; then
    export ANDROID_NDK_HOME="$ANDROID_NDK_LATEST_HOME"
fi
idyll="${MIRA_IDYLL:-idyll}"
# An Idyll that builds for another system itself does, and says where it put the library.
if "$idyll" build --help 2>&1 | grep -q -- '--target'; then
    # The Silo it will use, looked for as it looks: the one named, the one idyllup says is its,
    # the one beside it, or the one on the path.
    beside=$(dirname "$(command -v "$idyll")")
    silo=$IDYLL_SILO
    [ -n "$silo" ] || silo=$(head -n 1 "$beside/idyll.silo" 2>/dev/null || true)
    [ -n "$silo" ] || silo=$beside/silo
    [ -x "$silo" ] || silo=$(command -v silo)
    sh "$here/scripts/silo-runtime.sh" "$silo" "$target"
    built=$("$idyll" build --release --target "$target" "$work/$title" | tail -n 1)
else
    # One that can't is built for this machine first (only its Cut is wanted): with no iOS
    # version named, which would have the linker build for an iPhone the libraries made for
    # this Mac. Silo then builds the Cut for the other system.
    env -u IPHONEOS_DEPLOYMENT_TARGET "$idyll" build --release "$work/$title" >&2
    cut="$work/$title/target/release/link/silo/$title.cut"
    if [ ! -f "$cut" ]; then
        echo "Idyll built no Cut of $title" >&2
        exit 1
    fi
    (cd "$(dirname "$cut")" && "${MIRA_MEADOW:-meadow}" cut --runtime silo --no-run --target "$target" "$title.cut" >&2)
    # Silo puts a build for another system under its triple, and one for this system without.
    found() { find "$(dirname "$cut")/target" "$@" \( -name "lib$title.so" -o -name "lib$title.a" \) | head -n 1; }
    built=$(found -path "*/$target/*")
    [ -n "$built" ] || built=$(found)
fi
if [ -z "$built" ] || [ ! -f "$built" ]; then
    echo "no library of $title was built for $target" >&2
    exit 1
fi
cp "$built" "$out/"
echo "$out/$(basename "$built")"

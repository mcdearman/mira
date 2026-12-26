#!/bin/sh
# Sees that Silo, which builds Idyll's programs, has its runtime for another system: the
# library every program it builds for that system is linked with.
#
#     scripts/silo-runtime.sh <silo> <target, as aarch64-linux-android>
#
# A release of Silo carries the runtime of the system it runs on and no other's. Where that is
# still so, the one that is missing is built here from Silo's own sources, at the very commit
# that this `silo` says it is (the two have to agree), and put where it looks: in
# `lib/<target>/` beside it. A release that comes with the phones' runtimes there, as Meadow's
# did, is left as it is, and nothing is fetched or built.
#
# Needs Rust, by rustup, and for Android the NDK (ANDROID_NDK_HOME).
set -e
silo=$1
target=$2
lib="$(cd "$(dirname "$silo")" && pwd)/lib/$target/libsilo.a"
if [ -f "$lib" ] || [ -n "$SILO_RUNTIME" ]; then
    exit 0
fi
# `silo 0.1.0-nightly (2026-12-26 444eba9)`, or `silo 0.1.0` for a version.
says=$("$silo" --version)
at=$(printf '%s\n' "$says" | sed -n 's/.* \([0-9a-f]\{7,40\}\)).*/\1/p')
[ -n "$at" ] || at="v$(printf '%s\n' "$says" | cut -d' ' -f2)"
echo "building Silo's runtime for $target, from Silo at $at" >&2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL "https://github.com/idyll-org/Silo/archive/$at.tar.gz" | tar -xz -C "$work" --strip-components 1
case "$target" in
    *-linux-android)
        # What C there is in it is compiled by the NDK's clang, for the oldest Android that Silo
        # links for.
        for bin in "${ANDROID_NDK_HOME:?the Android NDK is needed}"/toolchains/llvm/prebuilt/*/bin; do
            lower=$(printf '%s' "$target" | tr - _)
            export "CC_$lower=$bin/${target}24-clang" "AR_$lower=$bin/llvm-ar"
        done
        ;;
esac
rustup target add "$target" >&2
# In a folder of its own, whatever the build this is part of has been told.
env -u RUSTFLAGS -u CARGO_BUILD_TARGET CARGO_TARGET_DIR="$work/target" \
    cargo build --locked --release --lib -p silo --target "$target" --manifest-path "$work/Cargo.toml" >&2
mkdir -p "$(dirname "$lib")"
cp "$work/target/$target/release/libsilo.a" "$lib"

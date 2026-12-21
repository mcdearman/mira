#!/bin/sh
# The full suite. CI runs exactly this, and so should anyone about to merge into master.
#
#     scripts/check.sh           build, test, lint, and build every example plugin
#     scripts/check.sh --miri    also run the ECS tests under Miri (needs nightly + miri)
#     scripts/check.sh --miri-only
#     scripts/check.sh --tsan-only   the ECS tests under ThreadSanitizer (nightly + rust-src)
#
# The Idyll script tests skip themselves when Idyll isn't installed (MIRA_IDYLL, or `idyll`
# on the path; scripts/install-idyll.sh fetches it). Set MIRA_REQUIRE_IDYLL=1 (as CI does) to
# make a missing Idyll a failure instead.
set -eu
cd "$(dirname "$0")/.."

step() { printf '\n== %s\n' "$1"; }

miri() {
    step "miri"
    # The systems' worker threads live as long as the process, which Miri counts as a leak;
    # the flag turns that check off (and with it the check for leaked memory).
    MIRIFLAGS="${MIRIFLAGS:-} -Zmiri-ignore-leaks" cargo +nightly miri test -p mira_ecs
}

tsan() {
    step "thread sanitizer"
    # The ECS's tests again with every access to memory watched for two threads reaching
    # it at once with no order between them. The standard library is built the same way,
    # so what it does is seen too; that needs the nightly toolchain and its source.
    host=$(rustc +nightly -vV | sed -n 's/^host: //p')
    RUSTFLAGS="-Zsanitizer=thread" cargo +nightly test -p mira_ecs --lib \
        -Zbuild-std --target "$host" --target-dir target/tsan
}

if [ "${1:-}" = "--miri-only" ]; then
    miri
    exit 0
fi

if [ "${1:-}" = "--tsan-only" ]; then
    tsan
    exit 0
fi

# A workflow file that doesn't parse fails without running anything, so catch it here.
if command -v actionlint >/dev/null 2>&1; then
    step "workflows"
    actionlint
fi

step "build"
cargo build --workspace --all-targets

step "test"
cargo test --workspace

step "clippy"
cargo clippy --workspace --all-targets -- -D warnings

step "example plugins"
plugins/pulse/build.sh
if command -v "${MIRA_IDYLL:-idyll}" >/dev/null 2>&1; then
    plugins/swirl/build.sh
    plugins/chase/build.sh
elif [ "${MIRA_REQUIRE_IDYLL:-0}" = 1 ]; then
    echo "Idyll is required (MIRA_REQUIRE_IDYLL=1) but not installed" >&2
    exit 1
else
    echo "Idyll not installed: the Idyll plugins were not built"
fi

if [ "${1:-}" = "--miri" ]; then
    miri
fi

printf '\nAll checks passed.\n'

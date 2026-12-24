#!/bin/sh
# Fetches Idyll, and the runtimes its programs are built and run on, from their releases,
# into a folder, for the engine to build scripts with: CI's way of having them.
#
#     scripts/install-idyll.sh <folder> [channel, nightly unless named]
#
# Says what to set (MIRA_IDYLL, and for an Idyll that runs on Meadow IDYLL_MEADOW and
# MIRA_MEADOW), and when run by GitHub Actions sets it for the steps after. Elsewhere, installing Idyll as its README says does as well.
set -e
into=$1
channel=${2:-nightly}
case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) target=x86_64-unknown-linux-gnu; pack=tar.gz ;;
    Linux-aarch64) target=aarch64-unknown-linux-gnu; pack=tar.gz ;;
    Darwin-arm64) target=aarch64-apple-darwin; pack=tar.gz ;;
    Darwin-x86_64) target=x86_64-apple-darwin; pack=tar.gz ;;
    MINGW*-x86_64 | MSYS*-x86_64 | CYGWIN*-x86_64) target=x86_64-pc-windows-msvc; pack=zip ;;
    *) echo "no Idyll release for $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac
mkdir -p "$into"
exe=""
[ "$pack" = zip ] && exe=.exe
# Unpacks the release `$3` of `$1` (from the repository `$2`) into `$into/$1`.
fetch() {
    archive="$into/$1.$pack"
    curl -fsSL -o "$archive" "https://github.com/$2/releases/download/$3/$1-$target.$pack"
    mkdir -p "$into/$1"
    if [ "$pack" = zip ]; then
        powershell -NoProfile -Command "Expand-Archive -Force '$archive' '$into/$1'"
    else
        tar -xzf "$archive" -C "$into/$1"
    fi
}
fetch idyll idyll-org/idyll "$channel"
idyll=$(find "$into/idyll" -name "idyll$exe" -type f | head -n 1)
"$idyll" --version
said() { echo "$1"; [ -z "${GITHUB_ENV:-}" ] || echo "$1" >> "$GITHUB_ENV"; }
said "MIRA_IDYLL=$idyll"
# What Idyll's programs are built and run on, as its release says (`requires`): its own
# runtimes, Glade and Silo, which it finds beside itself; or, in a release from before they
# were Idyll's, Meadow, which carried both.
if grep -q '^silo' "$(dirname "$idyll")/requires" 2>/dev/null; then
    for runtime in glade silo; do
        repo=idyll-org/$(printf '%s' "$runtime" | cut -c1 | tr '[:lower:]' '[:upper:]')$(printf '%s' "$runtime" | cut -c2-)
        fetch "$runtime" "$repo" "$channel" || fetch "$runtime" "$repo" edge
        found=$(find "$into/$runtime" -name "$runtime$exe" -type f | head -n 1)
        cp "$found" "$(dirname "$idyll")/"
        # And whatever the runtime keeps beside itself (its libraries for other systems).
        cp -R "$(dirname "$found")"/. "$(dirname "$idyll")/"
    done
    "$(dirname "$idyll")/silo$exe" --version || true
else
    fetch meadow meadow-lang/meadow "$channel"
    meadow=$(find "$into/meadow" -name "meadow$exe" -type f | head -n 1)
    "$meadow" --version
    said "IDYLL_MEADOW=$meadow"
    said "MIRA_MEADOW=$meadow"
    [ -z "${GITHUB_PATH:-}" ] || dirname "$meadow" >> "$GITHUB_PATH"
fi

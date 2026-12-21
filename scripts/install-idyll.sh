#!/bin/sh
# Fetches Idyll, and the Meadow runtimes its programs are built and run on, from their
# releases, into a folder, for the engine to build scripts with: CI's way of having them.
#
#     scripts/install-idyll.sh <folder> [channel, nightly unless named]
#
# Says what to set (MIRA_IDYLL, IDYLL_MEADOW, MIRA_MEADOW), and when run by GitHub Actions
# sets it for the steps after. Elsewhere, installing Idyll as its README says does as well.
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
for language in idyll meadow; do
    archive="$into/$language.$pack"
    curl -fsSL -o "$archive" "https://github.com/meadow-lang/$language/releases/download/$channel/$language-$target.$pack"
    mkdir -p "$into/$language"
    if [ "$pack" = zip ]; then
        powershell -NoProfile -Command "Expand-Archive -Force '$archive' '$into/$language'"
    else
        tar -xzf "$archive" -C "$into/$language"
    fi
done
exe=""
[ "$pack" = zip ] && exe=.exe
idyll=$(find "$into/idyll" -name "idyll$exe" -type f | head -n 1)
meadow=$(find "$into/meadow" -name "meadow$exe" -type f | head -n 1)
"$idyll" --version
"$meadow" --version
echo "MIRA_IDYLL=$idyll"
echo "IDYLL_MEADOW=$meadow"
echo "MIRA_MEADOW=$meadow"
if [ -n "$GITHUB_ENV" ]; then
    { echo "MIRA_IDYLL=$idyll"; echo "IDYLL_MEADOW=$meadow"; echo "MIRA_MEADOW=$meadow"; } >> "$GITHUB_ENV"
    dirname "$meadow" >> "$GITHUB_PATH"
fi

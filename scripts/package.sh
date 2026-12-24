#!/bin/sh
# Packages a release build for one platform, into dist/:
#
#   mira-<version>-<target>.tar.gz (.zip on Windows): the programs (the engine app `mira`,
#   `mira-live`, `mira-play`, `mira-mcp`, `mira-debug`, `mira-plugin-check` and the plugin
#   host `mira-host`), the rehearsal's two actors, and everything needed to write plugins
#   without building the engine (the C header, the Idyll and Rust bindings, the examples).
#
#   On macOS also mira-live-<version>-macos-apple-silicon.zip: Mira Live as an app to drag
#   into Applications, signed ad hoc (Apple silicon runs nothing unsigned), not notarized.
#
#     scripts/package.sh <version> <target>
#
# after `cargo build --release -p mira_app --bins` and `cargo build --release --example host`.
set -eu
cd "$(dirname "$0")/.."
version=$1
target=$2
name="mira-$version-$target"
stage="dist/$name"

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*|Windows_NT) exe=.exe ;;
  *) exe= ;;
esac

# What the rehearsal (`mira-live --rehearsal`) is played with; the rest of res/ is the
# samples' and stays in the repository.
actors="res/paris/models/gentleman.glb res/paris/models/market_woman.glb"

rm -rf "$stage"
mkdir -p "$stage/bin" "$stage/crates" "$stage/res/paris/models"
for program in mira mira-live mira-play mira-mcp mira-debug mira-plugin-check; do
  cp "target/release/$program$exe" "$stage/bin/"
done
cp "target/release/examples/host$exe" "$stage/bin/mira-host$exe"
for actor in $actors; do cp "$actor" "$stage/$actor"; done
cp -R include bindings plugins "$stage/"
cp -R crates/mira_plugin "$stage/crates/"
cp README.md LICENSE docs/PLUGINS.md "$stage/"
# The example plugins expect to be built from a checkout; say so rather than ship scripts
# that point at paths the package doesn't have.
find "$stage/plugins" -name build.sh -delete

if [ -n "$exe" ]; then
  (cd dist && 7z a -bso0 "$name.zip" "$name")
  echo "packaged dist/$name.zip"
else
  tar -czf "dist/$name.tar.gz" -C dist "$name"
  echo "packaged dist/$name.tar.gz"
fi
rm -rf "$stage"

if [ "$(uname -s)" = Darwin ]; then
  app="dist/Mira Live.app"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/res/paris/models"
  cp target/release/mira-live "$app/Contents/MacOS/mira-live"
  for actor in $actors; do cp "$actor" "$app/Contents/Resources/$actor"; done
  cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Mira Live</string>
  <key>CFBundleIdentifier</key><string>dev.mira.Live</string>
  <key>CFBundleExecutable</key><string>mira-live</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version#v}</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
  codesign --force --deep --sign - "$app"
  (cd dist && ditto -c -k --keepParent "Mira Live.app" "mira-live-$version-macos-apple-silicon.zip")
  rm -rf "$app"
  echo "packaged dist/mira-live-$version-macos-apple-silicon.zip"
fi

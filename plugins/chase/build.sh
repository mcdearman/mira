#!/bin/sh
# Builds the Idyll example plugin into Cargo's output directory, where the examples look for
# it. Needs Idyll. Usage: plugins/chase/build.sh [debug|release]
set -eu
root=$(cd "$(dirname "$0")/../.." \&\& pwd)
exec "$root/bindings/idyll/build-plugin.sh" chase "$root/plugins/chase/Chase.idl" "$root/target/${1:-debug}"

#!/bin/sh
# tools/package.sh: the wheel of the Python host and SDK with the plugins, in dist/ (or in DIST). The command with all plugins is
# packaged by pparse-models; `./do menuconfig` and `./do configured` make one with those that you choose.
set -eu
cd "$(dirname "$0")/.."
DIST=${DIST:-$PWD/dist}
mkdir -p "$DIST"
./tools/bare.sh
python3 tools/wheel.py "$DIST"
ls "$DIST"/thirdparty_pparse-*.whl

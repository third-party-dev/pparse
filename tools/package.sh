#!/bin/sh
# tools/package.sh: the wheel of the Python host and SDK, in dist/ (or in DIST). The command with all plugins is
# packaged by pparse-models; `./do menuconfig` and `./do configured` make one with those that you choose.
set -eu
cd "$(dirname "$0")/.."
DIST=${DIST:-$PWD/dist}
mkdir -p "$DIST"
rm -rf python/build
python3 -m pip wheel --quiet --no-deps --no-build-isolation --wheel-dir "$DIST" ./python
ls "$DIST"/thirdparty_pparse-*.whl
rm -rf python/build

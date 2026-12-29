#!/bin/sh
# tools/build.sh: the release builds of the hosts and of every plugin, native and WASM. The tests load these.
# And pparse-view (view/), which uses pparse and is no part of it; --no-view leaves it out.
# With --debug, only the native ones, as debug builds in target/debug.
set -eu
cd "$(dirname "$0")/../rust"
view=yes debug=
for a in "$@"; do
  case $a in --no-view) view= ;; --debug) debug=yes ;; *) echo "build.sh: unknown option $a" >&2; exit 2 ;; esac
done
if [ -n "$debug" ]; then
  cargo build --offline --workspace
  [ -z "$view" ] || (cd ../view/rust && cargo build --offline --locked)
  exit 0
fi
cargo build --offline --release --workspace
# shellcheck disable=SC2046
cargo build --offline --release --target wasm32v1-none -p pparse-web $(ls plugins | sed 's/^/-p pparse-plugin-/')
[ -z "$view" ] || (cd ../view/rust && cargo build --offline --release --locked)

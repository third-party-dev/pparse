#!/bin/sh
# tools/build.sh: the release builds of the hosts and of every plugin, native and WASM. The tests load these.
# And pparse-view (view/), which uses pparse and is no part of it; --no-view leaves it out.
set -eu
cd "$(dirname "$0")/../rust"
cargo build --offline --release --workspace
# shellcheck disable=SC2046
cargo build --offline --release --target wasm32v1-none -p pparse-web $(ls plugins | sed 's/^/-p pparse-plugin-/')
[ "${1:-}" = "--no-view" ] || (cd ../view/rust && cargo build --offline --release --locked)

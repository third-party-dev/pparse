#!/bin/sh
# pparse test entry point (Justfile: `just test`, `just test-full`).
#
#   tools/test.sh          fast: builds, Rust tests (without the truncation sweep), Python tests without the
#                          two-host, truncation and XML sweeps
#   tools/test.sh --full   everything: also the Rust truncation sweep (debug build), the Python
#                          truncation sweep, the two-host runs (native + wasm, both hosts), the XML tests (both
#                          writers and readers, xmllint validation), and the release-mode
#                          million-node XML memory test
#
# Needs: cargo (offline), the wasm32v1-none target (`rustup target add wasm32v1-none`), python3, xmllint for
# the schema checks (skipped without it). wasmtime-py is optional: without it the Python host skips WASM.
set -eu
cd "$(dirname "$0")/.."
full=0
[ "${1:-}" = "--full" ] && full=1
step() { printf '\n== %s\n' "$*"; }

step "build: host and plugins (native release), plugins (wasm)"
./tools/build.sh

step "the table of WASM sizes is there for every plugin"
python3 tools/wasm_sizes.py --check

step "rust tests"
if [ $full = 1 ]; then
    (cd rust && cargo test --offline --workspace)
    (cd rust && cargo test --offline --release -p pparse-xml --test memory)
    # Random damage to the answers of sources and to core files, a minute each.
    (cd rust && PPARSE_FUZZ_SECONDS=60 cargo test --offline -p pparse-platform -p pparse-source-dump --test memory --test dump damage)
else
    (cd rust && cargo test --offline --workspace -- --skip every_prefix_of_every_fixture)
fi

step "native plugins without libc"
./tools/bare.sh
if [ "$(uname -sm)" = "Linux x86_64" ]; then
    (cd rust && CARGO_TARGET_DIR=target/bare RUSTFLAGS="--cfg pparse_bare --cfg pparse_alone" cargo test --offline -p pparse-sdk --lib bare)
fi

step "hunting, an option of the build"
(cd rust && CARGO_TARGET_DIR=target/hunt cargo test --offline -p pparse-core -p pparse-host --features hunt --test hunt --test live_codec)
# The tests in Python bury fixtures and hunt for them with this one.
(cd rust && CARGO_TARGET_DIR=target/hunt cargo build --offline --release -p pparse-host --features catalog,source-dump)

step "the XML schema is what the CDDL says"
python3 tools/xsd/make_xsd.py --check

step "python tests"
if [ $full = 1 ]; then python3 tools/quick.py --python; else python3 tools/quick.py --python --fast; fi

step "damaged streams of every codec"
if [ $full = 1 ]; then seconds=60; else seconds=5; fi
(cd rust && cargo build --offline --workspace 2>&1 | tail -n 1)
python3 tools/fuzz_codecs.py --seconds $seconds

#!/bin/sh
# Builds the example plugin as a shared library and a wasm module and lists their exports
# (acceptance check of the SDK). Run from the rust/ workspace directory.
set -eu
cargo build --release -p pparse-plugin-example
cargo build --release -p pparse-plugin-example --target wasm32v1-none
echo "== shared library: exactly one global symbol expected"
nm -D --defined-only target/release/libpparse_plugin_example.so | grep -i pparse
echo "== wasm: no imports; memory and pparse_* exports expected"
python3 -I plugins/example/wasm-exports.py target/wasm32v1-none/release/pparse_plugin_example.wasm

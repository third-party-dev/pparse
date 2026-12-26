#!/bin/sh
# Runs inside the container built from this directory's Dockerfile.
set -eu
out=/tmp/wasm; mkdir -p "$out"; cd /check
rustc --version; clang --version | head -1
# Rust, recommended profile build.
rustc --target wasm32v1-none --crate-type cdylib -C panic=abort -C opt-level=z \
  -C target-feature=+sign-ext,+nontrapping-fptoint,+bulk-memory,+multivalue \
  plugin.rs -o "$out/rust-profile.wasm"
# Rust, wasm32-unknown-unknown defaults (for comparison).
rustc --target wasm32-unknown-unknown --crate-type cdylib -C panic=abort -C opt-level=z \
  plugin.rs -o "$out/rust-default.wasm"
# Rust, wasm32-unknown-unknown with the feature flags only (prebuilt core keeps its defaults).
rustc --target wasm32-unknown-unknown --crate-type cdylib -C panic=abort -C opt-level=z \
  -C target-feature=-reference-types,-simd128,-relaxed-simd,-atomics,-exception-handling,-gc,-tail-call,-extended-const,-wide-arithmetic \
  plugin.rs -o "$out/rust-unknown-flags.wasm"
# C, clang defaults and clang restricted to the profile.
cflags="--target=wasm32 -O2 -nostdlib -Wl,--no-entry"
clang $cflags plugin.c -o "$out/c-default.wasm"
clang $cflags -mcpu=mvp -mmutable-globals -msign-ext -mnontrapping-fptoint -mbulk-memory -mmultivalue \
  plugin.c -o "$out/c-profile.wasm"
python3 features.py "$out"/*.wasm
# Feature fixtures.
w() { printf '%s\n' "$2" > "$out/$1.wat"; }
w ok-features '(module (memory (export "memory") 1)
  (func (export "f") (param i32 f32) (result i32 i32)
    (memory.fill (i32.const 0) (i32.const 0) (i32.const 1))
    (i32.extend8_s (local.get 0)) (i32.trunc_sat_f32_s (local.get 1))))'
w simd '(module (func (drop (v128.const i32x4 0 0 0 0))))'
w threads '(module (memory 1 1 shared))'
w import '(module (import "env" "f" (func)))'
w reference-types '(module (table 1 externref))'
w multi-memory '(module (memory 1) (memory 1))'
w memory64 '(module (memory i64 1))'
w tail-call '(module (func $f (return_call $f)))'
w extended-const '(module (global i32 (i32.add (i32.const 1) (i32.const 2))))'
/check/checker/target/release/pparse-wasm-profile-check \
  accept:"$out/rust-profile.wasm" accept:"$out/c-profile.wasm" accept:"$out/ok-features.wat" \
  reject:"$out/simd.wat" reject:"$out/threads.wat" reject:"$out/import.wat" \
  reject:"$out/reference-types.wat" reject:"$out/multi-memory.wat" reject:"$out/memory64.wat" \
  reject:"$out/tail-call.wat" reject:"$out/extended-const.wat"
echo "informational (not part of the pass/fail result):"
/check/checker/target/release/pparse-wasm-profile-check \
  accept:"$out/rust-default.wasm" accept:"$out/rust-unknown-flags.wasm" accept:"$out/c-default.wasm" || true

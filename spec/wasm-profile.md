# WASM profile v1

Plugins are wasm32 modules that export `memory` and the ABI v1 functions
([abi-v1.md](abi-v1.md)) and import nothing.

## Features

| Allowed | Rejected |
|---|---|
| WebAssembly 1.0 (MVP), mutable globals, sign extension, non-trapping float-to-int, bulk memory, multi-value | threads and shared memory, SIMD and relaxed SIMD, memory64, multiple memories, reference types (including the overlong `call_indirect` table-index encoding), function references, GC, tail calls, exception handling, extended constants, wide arithmetic, custom page sizes, the Component Model, **any import** |

The host configures each backend to exactly this profile, validates the
module, then rejects it if it declares any import, all before
instantiation. Every plugin's tests run under every enabled backend. Runtime
fuel is a safety limit, separate from the host step budget.

## Build flags per toolchain

**Rust (1.95.0).** Build for `wasm32v1-none`, whose prebuilt `core` and
`alloc` are WebAssembly 1.0 only, and add the allowed post-1.0 features:

```sh
rustc --target wasm32v1-none --crate-type cdylib -C panic=abort -C opt-level=z \
  -C target-feature=+sign-ext,+nontrapping-fptoint,+bulk-memory,+multivalue plugin.rs
```

(or the same `-C target-feature` in `RUSTFLAGS` with
`cargo build --target wasm32v1-none`). Do **not** use
`wasm32-unknown-unknown`. Its defaults are bulk-memory, multivalue,
mutable-globals, nontrapping-fptoint, reference-types and sign-ext, and it
encodes `call_indirect` table indexes in the overlong form
(`call-indirect-overlong`). `-C target-feature=-reference-types` removes
reference-types from our code but leaves `call-indirect-overlong`, and the
prebuilt `core` keeps its defaults. The check below shows both builds are
rejected by wasmi and wasmtime configured to the profile ("zero byte
expected" at the first indirect call).

Exporting the ABI needs `#[unsafe(no_mangle)]`, which the `unsafe_code`
lint flags. A plugin crate can therefore not be `forbid(unsafe_code)` if it
writes the exports itself; the Rust SDK (M1) provides the export shim, and
plugin crates stay `forbid(unsafe_code)`.

**C (clang).** clang 14 (Debian bookworm) with `--target=wasm32` defaults to
the MVP CPU with no extra features (it writes no `target_features` section),
which is inside the profile. To use the allowed features:

```sh
clang --target=wasm32 -O2 -nostdlib -Wl,--no-entry \
  -mcpu=mvp -mmutable-globals -msign-ext -mnontrapping-fptoint -mbulk-memory -mmultivalue plugin.c
```

Export functions with `__attribute__((export_name("pparse_step")))` and so on.
Newer clang releases enable more features by default (the `generic` CPU
gained reference-types and others), so always pass `-mcpu=mvp` plus the list.

**Zig.** Not available on the test machine or in the check image;
unconfirmed. Zig uses LLVM, so `-mcpu=mvp+sign_ext+nontrapping_fptoint+bulk_memory+multivalue+mutable_globals`
is the expected equivalent; confirm before relying on it.

## Runtime configuration

**wasmi 2.0.6** (`rust/pparse-wasm`, for pparse and yannt): enable mutable globals, sign extension, saturating
float-to-int, multi-value and bulk memory; disable reference types, multi
memory, tail calls, extended constants, custom page sizes, memory64 and wide
arithmetic; build without the `simd` feature. Then reject
`module.imports().count() != 0`. Build with the feature `portable-dispatch`:
the default goes from one instruction to the next with a call that the
compiler has to turn into a jump, and where it does not, a step that only
takes long overflows the host's stack and ends the process. Parsing real
files took 1.2 to 1.8 times as long with it.

**wasmtime 48.0.12:** enable bulk memory and multi-value; disable SIMD,
relaxed SIMD, threads, memory64, multi memory, reference types, function
references, GC, tail calls, extended constants, custom page sizes and wide
arithmetic. Then reject any import. In 48.0.12 the threads switch needs the
`threads` cargo feature and the reference-types, function-references and GC
switches need `gc` (with a collector such as `gc-null`) just to be turned
off. Hosts must also disable any newer proposals a later release exposes.

## The check

`rust/tools/wasm-profile/run.sh` builds a container (pinned Rust 1.95.0,
Debian clang 14 and lld, wasmi 2.0.6, wasmtime 48.0.12 and wat 1.264.0 via
`checker/Cargo.lock`) and runs `check.sh` offline. It:

1. builds `plugin.rs` for `wasm32v1-none` with the flags above, for
   `wasm32-unknown-unknown` with defaults, and with the old feature flags;
   builds `plugin.c` with clang defaults and with the profile flags. The
   plugins make an indirect call, which is where the encodings differ;
2. prints each module's imports and `target_features` section;
3. requires both runtimes to accept the two profile builds and a module
   using every allowed feature, and to reject modules using SIMD, shared
   memory, an import, reference types, multiple memories, memory64, tail
   calls and extended constants; it exits non-zero otherwise;
4. reports, without failing, how the runtimes judge the other builds.

Result on 2026-12-18: all required checks passed; the
`wasm32-unknown-unknown` builds (default and with the old flags) were
rejected by both runtimes; clang's default build was accepted. These tools
are test-only and never runtime dependencies.

Sources: [Rust wasm32v1-none](https://doc.rust-lang.org/stable/rustc/platform-support/wasm32v1-none.html),
[Rust wasm32-unknown-unknown](https://doc.rust-lang.org/stable/rustc/platform-support/wasm32-unknown-unknown.html),
[wasmtime configuration](https://docs.wasmtime.dev/api/wasmtime/struct.Config.html).

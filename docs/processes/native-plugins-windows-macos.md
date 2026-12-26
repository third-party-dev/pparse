# Native plugins on Windows and macOS: a manual run

The loaders (`rust/pparse-platform/src/{native,object}.rs`, `python/thirdparty/pparse/{loaders,objects}.py`) are type-checked for
`x86_64-pc-windows-gnu`, `x86_64-apple-darwin` and `aarch64-apple-darwin`, and what they read of a library is tested on libraries that
were linked for Windows and Apple silicon. Loading one takes the system itself. No CI machine does that yet, so it is done by hand.

On the machine, with Rust 1.95.0 (`rustup` reads `rust/rust-toolchain.toml`) and Python 3.10 or later, in `packages/pparse`:

    cd rust
    cargo test --release -p pparse-platform --lib
    cargo build --release -p pparse-host -p pparse-plugin-conformance -p pparse-plugin-json
    mkdir ../plug

Copy the plugins into `plug`. On Windows they are `target\release\pparse_plugin_conformance.dll` and `pparse_plugin_json.dll`, on macOS
`target/release/libpparse_plugin_conformance.dylib` and `libpparse_plugin_json.dylib`. Then, with `pparse.exe` on Windows:

    target/release/pparse plugins -v --plugins ../plug
    target/release/pparse parse ../plug/test.json --plugins ../plug --dump json --parse-id none

where `test.json` is a file with `{"a": [1, 2.5, "x"]}`. For the Python host, set `PYTHONPATH` to `packages/pparse/python`:

    python -m thirdparty.pparse plugins -v --plugins ../plug
    python -m thirdparty.pparse parse ../plug/test.json --plugins ../plug --dump json --parse-id none

**Expected.**
1. The tests pass.
2. `plugins` lists `conformance` and `json`, both `native`, on both hosts, and nothing is skipped.
3. `parse` prints the same dump on both hosts.
4. A plugin for the other processor (on a Mac with Apple silicon: built with `--target x86_64-apple-darwin`) in `plug` is skipped with
   "the plugin was built for another CPU".
5. A `.so` in `plug` is skipped with "a native plugin for another system".

**Type-checking on Linux** needs the targets (`rustup target add …`), and no linker:

    cargo check -p pparse-host --target x86_64-pc-windows-gnu
    cargo check -p pparse-host --target aarch64-apple-darwin

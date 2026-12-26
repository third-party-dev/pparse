#!/bin/sh
# tools/bare.sh [PACKAGE]: every native plugin of a package (this one, or the folder given) built without libc into rust/target/bare,
# and a check that each needs no other library and leaves no name open (rust/pparse-sdk/src/bare.rs). Linux on x86-64 only.
set -eu
[ "$(uname -sm)" = "Linux x86_64" ] || { echo "plugins without libc are only there for Linux on x86-64"; exit 0; }
cd "${1:-$(dirname "$0")/..}/rust"
# A target folder of its own: other flags build everything again.
export CARGO_TARGET_DIR=target/bare RUSTFLAGS="--cfg pparse_bare --cfg pparse_alone -C link-arg=-nostdlib"
# shellcheck disable=SC2046
cargo build --offline --release $(sed -n 's/^name = "\(pparse-plugin-.*\)"$/-p \1/p' plugins/*/Cargo.toml)
wrong=0 n=0
for lib in target/bare/release/libpparse_plugin_*.so; do
    n=$((n + 1))
    open=$(readelf -d "$lib" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p'; nm -D --undefined-only "$lib")
    [ -z "$open" ] || { echo "$lib needs" $open >&2; wrong=1; }
done
echo "$n plugins without libc"
exit $wrong

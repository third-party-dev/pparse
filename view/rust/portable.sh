#!/usr/bin/env bash
# Builds the program in a container with Debian 12, so that it also runs where glibc is older than here: target/portable/release/pparse-view.
set -euo pipefail
cd "$(dirname "$(realpath "${BASH_SOURCE[0]}")")"
. ../container.sh
rust=$(sed -n 's/^channel *= *"\(.*\)"$/\1/p' rust-toolchain.toml)
# RUSTUP_TOOLCHAIN: the one of the image as it is, without the target for WASM that rust-toolchain.toml would have it download.
crates=${CARGO_HOME:-$PWD/target/cargo}
mkdir -p "$crates" target/portable
contained build -v "$PWD/target/portable:$PWD/target/portable" -v "$crates:$crates" \
    -e CARGO_HOME="$crates" -e CARGO_TARGET_DIR="$PWD/target/portable" -e RUSTUP_TOOLCHAIN="$rust" -- cargo build --release --locked

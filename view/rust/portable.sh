#!/usr/bin/env bash
# Builds the program in a container with Debian 12, so that it also runs where glibc is older than here: target/portable/release/pparse-view.
set -euo pipefail
cd "$(dirname "$(realpath "${BASH_SOURCE[0]}")")"
top=$(realpath ../../..)
rust=$(sed -n 's/^channel *= *"\(.*\)"$/\1/p' rust-toolchain.toml)
# RUSTUP_TOOLCHAIN: the one of the image as it is, without the target for WASM that rust-toolchain.toml would have it download.
crates=${CARGO_HOME:-$PWD/target/cargo}
mkdir -p "$crates" target/portable
docker run --rm --init --user "$(id -u):$(id -g)" -e HOME=/tmp -w "$PWD" -v "$top:$top:ro" -v "$PWD/target/portable:$PWD/target/portable" -v "$crates:$crates" \
    -e CARGO_HOME="$crates" -e CARGO_TARGET_DIR="$PWD/target/portable" -e RUSTUP_TOOLCHAIN="$rust" "rust:$rust-bookworm" cargo build --release --locked

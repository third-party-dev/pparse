#!/bin/sh
# tools/rust.sh COMMAND ...: runs a command in the top folder of this package, with Rust and the crates that its builds need.
#
# Rust is the `cargo` in the PATH, or that of rustup in the home folder, or one in cache/ (here, or in the repository that this folder
# is in, if it has one). rust/rust-toolchain.toml says the version, which rustup gets. Crates are downloaded once.
#
# Each package with Rust has a copy of this file.
set -eu
cd "$(dirname "$0")/.."
if ! command -v cargo >/dev/null; then
  for d in "${CARGO_HOME:-$HOME/.cargo}" "$PWD/cache/rust/cargo" "$PWD/../../cache/rust/cargo"; do
    [ -x "$d/bin/cargo" ] || continue
    case $d in */cache/rust/cargo) CARGO_HOME=$(cd "$d" && pwd) RUSTUP_HOME=$(cd "$d/../rustup" && pwd); export CARGO_HOME RUSTUP_HOME ;; esac
    PATH=$d/bin:$PATH
    export PATH
    break
  done
fi
command -v cargo >/dev/null || { echo "Rust isn't here: https://rustup.rs says how to get it" >&2; exit 1; }
for d in rust view/rust ../pparse/rust; do
  if [ -f "$d/Cargo.toml" ]; then
    (cd "$d" && { cargo fetch --quiet --offline 2>/dev/null || { echo "== getting the crates of $d" >&2; cargo fetch; }; })
  elif [ "$d" = ../pparse/rust ] && grep -qs '\.\./pparse/' rust/*/Cargo.toml rust/plugins/*/Cargo.toml; then
    echo "this package is built with the source of pparse, which has to be beside it: $(cd .. && pwd)/pparse" >&2
    exit 1
  fi
done
exec "$@"

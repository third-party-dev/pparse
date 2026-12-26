#!/bin/sh
# link.sh OUT_DIR PLUGIN...: make one object per plugin for static linking into the host (yannt-24fe; plan 8.8).
#
# PLUGIN is an id (json, cuda_fatbin, ...): the folder in plugins/, whose Cargo.toml says what the crate is called. What is done to
# each one is in buildconfig/link-plugin.sh. The entry's pointer in the section pparse_plugins stays, and the host finds the plugin
# there. Then:
#   PPARSE_STATIC=OUT_DIR/json.o:OUT_DIR/safetensors.o cargo build --release -p pparse-host --features static-plugins
# Run from the rust folder of the package that has the plugins.
set -eu
tool=$(cd "$(dirname "$0")/../../../buildconfig" && pwd)/link-plugin.sh
OUT=$1; shift
mkdir -p "$OUT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}"
for id in "$@"; do
    [ -f "plugins/$id/Cargo.toml" ] || { echo "no plugin $id in $(pwd)/plugins" >&2; exit 1; }
    sh "$tool" "$OUT" "$id" "$(sed -n 's/^name = "\(.*\)"/\1/p' "plugins/$id/Cargo.toml" | head -n 1)"
    echo "$OUT/$id.o"
done

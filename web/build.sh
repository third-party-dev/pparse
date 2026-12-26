#!/bin/sh
# build.sh OUT [PLUGIN.wasm...]: build pparse-web and the json plugin for wasm, and put the demo with them in OUT (yannt-bf5g).
# More plugins are given as files of `cargo build --release --target wasm32v1-none`; pparse-models has a recipe with safetensors (`just web`).
# Then serve OUT over HTTP (python3 -m http.server -d OUT) and open demo.html. Run from this folder.
set -eu
OUT=$1; shift
HERE=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$OUT/plugins"
rm -f "$OUT"/plugins/*.wasm
list=json
for f in "$@"; do
  id=$(basename "$f" .wasm); id=${id#pparse_plugin_}
  cp -f "$f" "$OUT/plugins/$id.wasm"
  list="$list $id"
done
cd "$HERE/../rust"
RUSTFLAGS="-C target-feature=+sign-ext,+nontrapping-fptoint,+bulk-memory,+multivalue" \
  cargo build --offline --release --target wasm32v1-none -p pparse-web -p pparse-plugin-json
T=${CARGO_TARGET_DIR:-target}/wasm32v1-none/release
cp -f "$T/pparse_web.wasm" "$OUT/"
cp -f "$T/pparse_plugin_json.wasm" "$OUT/plugins/json.wasm"
echo "$list" | tr ' ' '\n' > "$OUT/plugins/list.txt"
cp -f "$HERE/demo.html" "$HERE/worker.mjs" "$HERE/pparse.mjs" "$OUT/"
echo "$OUT/demo.html"

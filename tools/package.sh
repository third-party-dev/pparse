#!/bin/sh
# tools/package.sh: what is given away of pparse, in dist/ (or in DIST). Builds first.
#
#   pparse-VERSION-linux-x86_64.tar.gz    the commands pparse and pparse-view, and every plugin, native and as WASM, for any Linux on x86-64
#   thirdparty_pparse-VERSION-*.whl       the wheel of the Python host and SDK, with the plugins
#   pparse-manual-VERSION.pdf, .epub, -web.tar.gz   (tools/package-manual.sh; MANUAL=no leaves them out)
#
# On another system the archive has the plain builds and says so in its name. `./do menuconfig` and `./do configured` make a pparse
# with the plugins that you choose. pparse-models packs its own plugins, and yannt-ws pparse-full, which is all in one file.
set -eu
cd "$(dirname "$0")/.."
DIST=${DIST:-$PWD/dist}
mkdir -p "$DIST"
DIST=$(cd "$DIST" && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' python/pyproject.toml | head -n 1)
name=pparse-$version-$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)
work=outputs/package
./tools/build.sh
if [ "$(uname -sm)" = "Linux x86_64" ]; then
  ./tools/bare.sh
  # With the C library inside, and plugins that need none, they run on any Linux.
  triple=x86_64-unknown-linux-gnu
  for d in "rust pparse-host" "view/rust pparse-view"; do
    # shellcheck disable=SC2086
    (set -- $d; cd "$1" && CARGO_TARGET_DIR=target/static RUSTFLAGS="-C target-feature=+crt-static" cargo build --offline --locked --release --target $triple -p "$2")
  done
  host=rust/target/static/$triple/release/pparse view=view/rust/target/static/$triple/release/pparse-view plugins=rust/target/bare/release static=--static
else
  host=rust/target/release/pparse view=view/rust/target/release/pparse-view plugins=rust/target/release static=
fi
rm -rf "$work"
mkdir -p "$work/$name/plugins" "$work/$name/wasm"
cp -f "$host" "$view" "$work/$name/"
for f in "$plugins"/libpparse_plugin_* rust/target/wasm32v1-none/release/pparse_plugin_*.wasm; do
  case $f in
    *_conformance.* | *_example.* | *.d | *.rlib) ;;
    *.wasm) cp -f "$f" "$work/$name/wasm/" ;;
    *) cp -f "$f" "$work/$name/plugins/" ;;
  esac
done
python3 tools/licenses.py "$work/$name/LICENSES-THIRD-PARTY.txt" $static --package . --rust view/rust
cat > "$work/$name/README" <<T
pparse $version

    ./pparse parse FILE
    ./pparse-view tui FILE       (needs tmux)

Both find their plugins in plugins/. wasm/ has the same ones as WebAssembly, which run in a sandbox: --plugins wasm takes those.
The formats of machine learning models are in pparse-models: unpack its archive, and copy its plugins and bundles into plugins/.
T
tar -czf "$DIST/$name.tar.gz" --owner=0 --group=0 -C "$work" "$name"
# It runs from where it is unpacked.
[ "$(env -u PPARSE_PLUGINS "$work/$name/pparse" plugins | grep -c native)" = "$(ls "$work/$name/plugins" | wc -l)" ] || { echo "the packed pparse does not load all of its plugins" >&2; exit 1; }
echo "$DIST/$name.tar.gz"
[ "$(uname -sm)" != "Linux x86_64" ] || python3 tools/wheel.py "$DIST"
ls "$DIST"/thirdparty_pparse-"$version"-*.whl
./tools/package-manual.sh pparse "$version" "$DIST"

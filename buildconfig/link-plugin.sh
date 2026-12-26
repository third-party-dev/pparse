#!/bin/sh
# link-plugin.sh OUT_DIR ID CRATE: make one plugin an object, OUT_DIR/ID.o, to link into the host.
#
# These are the steps of rust/tools/static/link.sh, where the reasons for them are. This one does a single plugin, so that several can
# run at once (each with a CARGO_TARGET_DIR of its own), and is told the name of the crate, which can have an underscore in it.
set -eu
OUT=$1; id=$2; crate=$3
cargo=${PPARSE_CARGO:-cargo}
$cargo rustc --offline --locked --quiet --release -p "$crate" --crate-type staticlib
ld -r --whole-archive "$CARGO_TARGET_DIR/release/libpparse_plugin_$id.a" -o "$OUT/$id.tmp.o"
renames=$(readelf -gW "$OUT/$id.tmp.o" | sed -n "s/^COMDAT group section .*\[\(.*\)\] contains.*/\1/p" | sort -u | while read -r sig; do printf -- "--redefine-sym %s=%s.pparse.%s " "$sig" "$sig" "$id"; done)
# shellcheck disable=SC2086
objcopy $renames --keep-global-symbol="pparse_plugin_v1_$id" "$OUT/$id.tmp.o" "$OUT/$id.o"
rm -f "$OUT/$id.tmp.o"
globals=$(nm -g --defined-only "$OUT/$id.o" | awk '{print $3}' | sort -u | tr '\n' ' ')
[ "$globals" = "pparse_plugin_v1_$id " ] || { echo "$id.o: globals other than its entry: $globals" >&2; exit 1; }

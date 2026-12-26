#!/bin/sh
# link-plugin.sh OUT_DIR ID CRATE: make one plugin an object, OUT_DIR/ID.o, to link into the host.
#
# Build the crate as a static library, partially link the whole archive into one relocatable object (ld -r), and keep only its entry
# symbol pparse_plugin_v1_ID global (objcopy --keep-global-symbol), so plugins built in any language, each with its own copy of its
# runtime, cannot collide. ELF (Linux) only so far: Mach-O and PE need their own section names (plan 8.8; yannt-k66y).
#
# Used by buildconfig.py, which runs several at once, each with a CARGO_TARGET_DIR of its own, and by rust/tools/static/link.sh.
set -eu
OUT=$1; id=$2; crate=$3
cargo=${PPARSE_CARGO:-cargo}
$cargo rustc --offline --locked --quiet --release -p "$crate" --crate-type staticlib
ld -r --whole-archive "$CARGO_TARGET_DIR/release/libpparse_plugin_$id.a" -o "$OUT/$id.tmp.o"
# A COMDAT group is merged across objects by its signature, whatever the binding of that symbol: give each group of this plugin a
# signature of its own (such as DW.ref.rust_eh_personality), or the linker keeps one plugin's copy and the others' local references
# point into a discarded section.
renames=$(readelf -gW "$OUT/$id.tmp.o" | sed -n "s/^COMDAT group section .*\[\(.*\)\] contains.*/\1/p" | sort -u | while read -r sig; do printf -- "--redefine-sym %s=%s.pparse.%s " "$sig" "$sig" "$id"; done)
# shellcheck disable=SC2086
objcopy $renames --keep-global-symbol="pparse_plugin_v1_$id" "$OUT/$id.tmp.o" "$OUT/$id.o"
rm -f "$OUT/$id.tmp.o"
globals=$(nm -g --defined-only "$OUT/$id.o" | awk '{print $3}' | sort -u | tr '\n' ' ')
[ "$globals" = "pparse_plugin_v1_$id " ] || { echo "$id.o: globals other than its entry: $globals" >&2; exit 1; }

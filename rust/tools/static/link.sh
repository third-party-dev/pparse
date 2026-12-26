#!/bin/sh
# link.sh OUT_DIR PLUGIN...: make one object per plugin for static linking into the host (yannt-24fe; plan 8.8).
#
# For each plugin id (json, safetensors, ...): build the crate as a static library, partially link the whole archive into one
# relocatable object (ld -r), and keep only its entry symbol pparse_plugin_v1_<id> global (objcopy --keep-global-symbol), so plugins
# built in any language, each with its own copy of its runtime, cannot collide. The entry's pointer in the section pparse_plugins
# stays, and the host finds the plugin there. Then:
#   PPARSE_STATIC=OUT_DIR/json.o:OUT_DIR/safetensors.o cargo build --release -p pparse-host --features static-plugins
# Run from the rust folder. ELF (Linux) only so far: Mach-O and PE need their own section names (plan 8.8; yannt-k66y).
set -eu
OUT=$1; shift
mkdir -p "$OUT"
TARGET=${CARGO_TARGET_DIR:-target}
for id in "$@"; do
    crate=pparse-plugin-$(echo "$id" | tr _ -)
    lib=$(echo "pparse_plugin_$id" | tr - _)
    cargo rustc --offline --release -p "$crate" --crate-type staticlib >/dev/null
    archive=$TARGET/release/lib$lib.a
    ld -r --whole-archive "$archive" -o "$OUT/$id.tmp.o"
    # A COMDAT group is merged across objects by its signature, whatever the binding of that symbol: give each group of this
    # plugin a signature of its own (such as DW.ref.rust_eh_personality), or the linker keeps one plugin's copy and the others'
    # local references point into a discarded section.
    renames=$(readelf -gW "$OUT/$id.tmp.o" | sed -n "s/^COMDAT group section .*\[\(.*\)\] contains.*/\1/p" | sort -u | while read -r sig; do printf -- "--redefine-sym %s=%s.pparse.%s " "$sig" "$sig" "$id"; done)
    # shellcheck disable=SC2086
    objcopy $renames --keep-global-symbol="pparse_plugin_v1_$id" "$OUT/$id.tmp.o" "$OUT/$id.o"
    rm -f "$OUT/$id.tmp.o"
    globals=$(nm -g --defined-only "$OUT/$id.o" | awk '{print $3}' | sort -u | tr '\n' ' ')
    [ "$globals" = "pparse_plugin_v1_$id " ] || { echo "$id.o: globals other than its entry: $globals" >&2; exit 1; }
    echo "$OUT/$id.o"
done

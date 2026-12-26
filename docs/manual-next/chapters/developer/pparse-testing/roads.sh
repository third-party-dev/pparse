road() { printf '%-22s ' "$1"; shift; "$@" | sha256sum | cut -c1-16; }

road 'as it comes'          pparse parse "$1"
road 'a token at a time'    pparse parse "$1" --budget 1
road 'a new plugin a step'  pparse parse "$1" --fresh-contexts
road 'both of these'        pparse parse "$1" --budget 1 --fresh-contexts
road 'Python host'          python3 -m thirdparty.pparse parse "$1"
export PPARSE_PLUGINS="$WASM:${PPARSE_PLUGINS##*:}"
road 'WebAssembly'          pparse parse "$1"

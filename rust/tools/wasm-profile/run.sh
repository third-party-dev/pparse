#!/bin/sh
# Build and run the WASM profile check container. Building it the first time needs a network.
set -eu
dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
engine=${PPARSE_CONTAINER_ENGINE:-docker}
image=${PPARSE_WASM_IMAGE:-pparse-wasm-profile:1}
"$dir/../../../tools/container.sh" "$image" "$dir/Dockerfile" "$dir"
"$engine" run --rm --network none "$image"

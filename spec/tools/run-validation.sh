#!/bin/sh
set -eu
spec_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
engine=${PPARSE_CONTAINER_ENGINE:-docker}
image=${PPARSE_CDDL_IMAGE:-pparse-cddl-ruby:0.12.14-1}
"$spec_dir/../tools/container.sh" "$image" "$spec_dir/tools/Dockerfile" "$spec_dir/tools"
"$engine" run --rm --network none --read-only \
    --memory "${PPARSE_CDDL_MEMORY:-4g}" --memory-swap "${PPARSE_CDDL_MEMORY:-4g}" --tmpfs /tmp:rw,noexec,nosuid,size=64m \
    -v "$spec_dir:/spec:ro" "$image"

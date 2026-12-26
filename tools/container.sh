#!/usr/bin/env bash
# container.sh IMAGE DOCKERFILE CONTEXT: makes the image for a check, once. It is kept as an archive in the cache (PPARSE_CACHE; by default
# that of the repository that this package is in, or else cache/ here), whose name has the hash of everything that it was made from, so that later no network is needed.
set -euo pipefail
image=$1 dockerfile=$2 context=$3
engine=${PPARSE_CONTAINER_ENGINE:-docker}
root=$(cd "$(dirname "$0")/.." && pwd)
[ -e "$root/../../scripts/cache-env.sh" ] && own=$root/../../cache || own=$root/cache
cache=${PPARSE_CACHE:-$own}/images
hash=$( (cat "$dockerfile"; cd "$context"; find . -type f ! -path '*/target/*' -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) | sha256sum | cut -c1-16)
archive=$cache/$(echo "$image" | tr ':/' '--')-$hash.tar.gz
if [ -f "$archive" ]; then
  # The image's own label says what it was made from.
  [ "$("$engine" image inspect -f '{{index .Config.Labels "pparse.from"}}' "$image" 2>/dev/null)" = "$hash" ] || "$engine" load -i "$archive"
else
  "$engine" build -t "$image" --label "pparse.from=$hash" -f "$dockerfile" "$context"
  mkdir -p "$cache"
  "$engine" save "$image" | gzip -1 > "$archive.part"
  mv "$archive.part" "$archive"
fi

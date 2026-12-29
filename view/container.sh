# Sourced by rust/portable.sh, app/run.sh and build.sh, in bash: docker, or podman where docker isn't there or not allowed.
# PPARSE_CONTAINER_ENGINE names one.
if [ -z "${PPARSE_CONTAINER_ENGINE:-}" ]; then
    for e in docker podman; do
        if command -v $e >/dev/null && $e info >/dev/null 2>&1; then PPARSE_CONTAINER_ENGINE=$e; break; fi
    done
fi
export PPARSE_CONTAINER_ENGINE=${PPARSE_CONTAINER_ENGINE:-}

# contained IMAGE [OPTION ...] -- COMMAND ...: runs in an image (app/images/IMAGE.Dockerfile), as this user, with pparse's folder at its own path, read-only. ../tools/container.sh
# makes the image once and keeps it in the cache.
contained() {
    local view top image=localhost/pparse-view-$1:1 as=(--user "$(id -u):$(id -g)")
    view=$(dirname "$(realpath "${BASH_SOURCE[0]}")")
    top=$(realpath "$view/..")
    [ -n "$PPARSE_CONTAINER_ENGINE" ] || { echo "error: neither docker nor podman can be used here" >&2; return 3; }
    "$view/../tools/container.sh" "$image" "$view/app/images/$1.Dockerfile" "$view/app/images" >&2
    [ "$PPARSE_CONTAINER_ENGINE" != podman ] || as+=(--userns=keep-id)
    shift
    # The options for the engine are before --, and the command after it.
    local options=()
    while [ "$1" != -- ]; do options+=("$1"); shift; done
    shift
    "$PPARSE_CONTAINER_ENGINE" run --rm --init "${as[@]}" -e HOME=/tmp -w "$PWD" -v "$top:$top:ro" "${options[@]}" "$image" "$@"
}

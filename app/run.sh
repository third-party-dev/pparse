#!/usr/bin/env bash
# Builds and tests the native app in containers (Dockerfile here), as WebKitGTK's files for building are seldom on a computer.
#   app/run.sh build         target/release/pparse-view-app; the pages have to be in dist/ (npm run build)
#   app/run.sh test [DIR]    its tests on a screen of their own, side by side; DIR: test the program of an unpacked package
set -euo pipefail
cd "$(dirname "$(realpath "${BASH_SOURCE[0]}")")"
command -v docker >/dev/null || { echo "app: docker is not there" >&2; exit 3; }
top=$(realpath ../../..)
me=(--rm --init --user "$(id -u):$(id -g)" -e HOME=/tmp -w "$PWD")
case "${1:-}" in
    build)
        docker build -q --target build -t pparse-view-app-build . >/dev/null
        crates=${CARGO_HOME:-$PWD/target/cargo}
        mkdir -p "$crates" target
        docker run "${me[@]}" -v "$top:$top:ro" -v "$PWD/target:$PWD/target" -v "$crates:$crates" -e CARGO_HOME="$crates" pparse-view-app-build cargo build --release --locked
        ;;
    test)
        docker build -q --target test -t pparse-view-app-test . >/dev/null
        if [ -n "${2:-}" ]; then
            dir=$(realpath "$2")
            me+=(-v "$dir:$dir:ro" -e PPARSE_VIEW_APP="$dir/pparse-view-app")
        fi
        if [ -n "${SHOTS:-}" ]; then me+=(-v "$(realpath "$SHOTS"):/shots" -e SHOTS=/shots); fi
        pids=()
        for t in "a click" "bytes are" "without a"; do
            timeout 120 docker run "${me[@]}" --shm-size 512m -v "$top:$top:ro" pparse-view-app-test xvfb-run -a -s "-screen 0 1360x860x24" node test/app.mjs "$t" &
            pids+=($!)
        done
        bad=0; for p in "${pids[@]}"; do wait "$p" || bad=1; done
        exit $bad
        ;;
    *) sed -n '2,4p' run.sh; exit 2 ;;
esac

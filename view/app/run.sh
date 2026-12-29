#!/usr/bin/env bash
# Builds and tests the native app in containers (images/), as WebKitGTK's files for building are seldom on a computer.
#   app/run.sh build         target/release/pparse-view-app; the pages have to be in dist/ (npm run build)
#   app/run.sh test [DIR]    its tests on a screen of their own, side by side; DIR: test the program of an unpacked package
set -euo pipefail
cd "$(dirname "$(realpath "${BASH_SOURCE[0]}")")"
. ../container.sh
me=()
case "${1:-}" in
    build)
        crates=${CARGO_HOME:-$PWD/target/cargo}
        mkdir -p "$crates" target
        contained build -v "$PWD/target:$PWD/target" -v "$crates:$crates" -e CARGO_HOME="$crates" -e RUSTUP_TOOLCHAIN="$(sed -n 's/^channel *= *"\(.*\)"$/\1/p' rust-toolchain.toml)" -- cargo build --release --locked
        ;;
    test)
        contained test -- true
        if [ -n "${2:-}" ]; then
            dir=$(realpath "$2")
            me+=(-v "$dir:$dir:ro" -e PPARSE_VIEW_APP="$dir/pparse-view-app")
        fi
        if [ -n "${SHOTS:-}" ]; then me+=(-v "$(realpath "$SHOTS"):/shots" -e SHOTS=/shots); fi
        pids=()
        for t in "a click" "bytes are" "without a"; do
            contained test ${me[@]+"${me[@]}"} --shm-size 512m -- timeout 120 xvfb-run -a -s "-screen 0 1360x860x24" node test/app.mjs "$t" &
            pids+=($!)
        done
        bad=0; for p in "${pids[@]}"; do wait "$p" || bad=1; done
        exit $bad
        ;;
    *) sed -n '2,4p' run.sh; exit 2 ;;
esac

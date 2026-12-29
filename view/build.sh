#!/usr/bin/env bash
# Builds pparse-view for the machine that this runs on.
#
#   ./build.sh           the same as vsix
#   ./build.sh vsix      the VS Code extension, with the program and all plugins and bundles of pparse in it
#   ./build.sh app       the native app and the views for a terminal, in a .tar.gz to unpack anywhere (Linux; needs docker)
#   ./build.sh dev       only what "code --extensionDevelopmentPath=extension" needs
#   ./build.sh test      build, and run all tests (they need Chrome, tmux, docker for the app, and an editor)
#   ./build.sh clean     remove what the builds made here (not the packages)
#
# With docker, on Linux on x86-64, the program in the packages also runs on older systems: Ubuntu 22.04, Debian 12, and newer ones.
# Without docker it needs a glibc as new as the one here.
#
# Options:
#   --plugins    build the plugins of pparse and pparse-models first (slow); else those that are there are taken
#   --out DIR    where the package goes, instead of dist/ at the top of the repository (or DIST)
set -euo pipefail
CALLER=$PWD
cd "$(dirname "$(realpath "${BASH_SOURCE[0]}")")"

die() { printf 'build: %s\n' "$*" >&2; exit 1; }
usage() { sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' build.sh; }

what="" out="" plugins=""
while [ $# -gt 0 ]; do
    case "$1" in
        -h | --help) usage; exit 0 ;;
        --plugins) plugins=yes ;;
        --out) [ -n "${2:-}" ] || die "--out needs a directory"; out=$2; shift ;;
        vsix | app | dev | test | clean) [ -z "$what" ] || die "one thing at a time"; what=$1 ;;
        *) die "unknown argument: $1 (see --help)" ;;
    esac
    shift
done
what=${what:-vsix}
out=${out:-${DIST:-$PWD/../../dist}}
# --out is relative to where the script was called from.
case "$out" in /*) ;; *) out=$CALLER/$out ;; esac

if [ "$what" = clean ]; then
    rm -rf rust/target app/target app/dist extension/dist outputs
    exit 0
fi

# The Rust and the crates in the cache of the workspace, if they are there.
if [ -f ../../scripts/cache-env.sh ]; then
    here=$PWD; cd ../..; . scripts/cache-env.sh; cd "$here"
fi
for c in cargo node npm; do command -v "$c" >/dev/null || die "$c not found"; done

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) target=linux-x64 so=so ;;
    Linux-aarch64) target=linux-arm64 so=so ;;
    Darwin-x86_64) target=darwin-x64 so=dylib ;;
    Darwin-arm64) target=darwin-arm64 so=dylib ;;
    *) die "no build for $(uname -s) on $(uname -m) yet" ;;
esac

if [ -n "$plugins" ]; then
    echo "==> plugins"
    ../pparse-models/tools/build.sh
fi
for p in pparse pparse-models; do
    compgen -G "../$p/rust/target/release/libpparse_plugin_*.$so" >/dev/null || die "the plugins of $p are not built: use --plugins"
done

echo "==> program"
# From its folder, where rust-toolchain.toml says which Rust.
(cd rust && cargo build --release --locked)
program=rust/target/release/pparse-view oldest=""
if [ "$what" = vsix ] || [ "$what" = app ]; then
    if [ "$target" = linux-x64 ] && command -v docker >/dev/null; then
        # Once more for the package, on an older system: a program takes the newest functions of the glibc it is built with.
        echo "==> program for older systems"
        rust/portable.sh
        program=rust/target/portable/release/pparse-view oldest=2.35
    else
        echo "No docker, or not Linux on x86-64: the program in the package is the one for this machine."
    fi
fi
echo "==> views and extension"
# Again only when what is wanted has changed.
if [ ! -f node_modules/.package-lock.json ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
    npm ci --no-audit --no-fund
    touch node_modules/.package-lock.json
fi
rm -rf extension/dist
npm run -s check
npm run -s build

if [ "$what" = test ] || [ "$what" = app ]; then
    if command -v docker >/dev/null && [ "$target" = linux-x64 ]; then
        echo "==> app"
        app/run.sh build
    elif [ "$what" = app ]; then
        die "the app is built with docker, on Linux on x86-64 only as yet"
    fi
fi
if [ "$what" = test ]; then
    echo "==> tests"
    ./run-tests.sh
    npm test --silent
    if [ -x app/target/release/pparse-view-app ] && command -v docker >/dev/null; then app/run.sh test; else echo "SKIPPED: the native app (no docker)"; fi
    node extension/test/editor.mjs
fi

# The program and all plugins into a folder.
fill() {
    mkdir -p "$1/plugins"
    cp -L "$program" "$1/"
    for p in pparse pparse-models; do
        for f in "../$p/rust/target/release/libpparse_plugin_"*."$so"; do
            # These two are for the tests of pparse.
            case "$f" in *_conformance.* | *_example.*) ;; *) cp -L "$f" "$1/plugins/" ;; esac
        done
        # A bundle is more than one file: the schemas lie beside it, and without them it is left out.
        [ ! -d "../$p/bundles" ] || cp -L "../$p/bundles/"* "$1/plugins/"
    done
    # What goes into the package has to run: with nothing but its own plugins it opens a zip in a tar in a gzip.
    printf '%s\n' '{"ask":"go","positions":[0,2,0,0]}' |
        env -u PPARSE_PLUGINS "$1/pparse-view" ask fixtures/run.tar.gz |
        grep -q '"codec":"zip"' || die "the packed program does not read the sample"
    # And all plugins and bundles have to load, one of a schema among them.
    local said; said=$(echo '{"ask":"attach"}' | env -u PPARSE_PLUGINS "$1/pparse-view" ask ../pparse/fixtures/plain.onnx)
    case "$said" in *'"skipped":[]'*) ;; *) die "plugins of the package do not load: $said" ;; esac
    case "$said" in *'"formats":["onnx"'*) ;; *) die "the packed program does not read ONNX: $said" ;; esac
    if [ "$so" = so ] && command -v objdump >/dev/null; then
        local libc; libc=$(objdump -T "$1/pparse-view" "$1"/plugins/*.so | grep -o 'GLIBC_[0-9.]*' | sed s/GLIBC_// | sort -Vu | tail -n 1)
        echo "It needs GLIBC $libc or newer where it runs."
        if [ -n "$oldest" ] && [ "$(printf '%s\n' "$libc" "$oldest" | sort -V | tail -n 1)" != "$oldest" ]; then
            die "the package needs GLIBC $libc, but should run with $oldest (Ubuntu 22.04): was a plugin built on a newer system?"
        fi
    fi
}
version=$(node -p 'require("./extension/package.json").version')

if [ "$what" = app ]; then
    echo "==> package"
    stage=$PWD/outputs/app/pparse-view
    rm -rf "$stage"
    fill "$stage"
    cp -L app/target/release/pparse-view-app README.md "$stage/"
    cp node_modules/dockview-core/LICENCE.md "$stage/LICENSE-dockview.md"
    mkdir -p "$out"
    file=$(realpath "$out")/pparse-view-$version-$target.tar.gz
    tar -C outputs/app --owner=0 --group=0 --numeric-owner -czf "$file" pparse-view
    echo "$file"
fi
[ "$what" = vsix ] || exit 0

echo "==> vsix"
# Put together in a folder of its own, so that nothing old gets in, and the extension in development goes on using the builds.
stage=$PWD/outputs/vsix
rm -rf "$stage"
mkdir -p "$stage" "$out"
cp -R extension/package.json extension/README.md extension/dist "$stage/"
echo '*.vsix' > "$stage/.vscodeignore"
fill "$stage/bin"

vsix=$out/pparse-view-$version-$target.vsix
(cd "$stage" && "$OLDPWD/node_modules/.bin/vsce" package --no-dependencies --allow-missing-repository --skip-license --target "$target" --out "$vsix")
echo "$(realpath "$vsix")"

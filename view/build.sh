#!/usr/bin/env bash
# Builds what is made with pparse-view, for the machine that this runs on. In the top folder, `./do build-vsix` and `./do build-app` call it.
#
#   ./build.sh vsix      the VS Code extension, with the program and all plugins of pparse in it
#   ./build.sh app       the native app and the views for a terminal, in a .tar.gz to unpack anywhere (Linux on x86-64; needs docker or podman)
#   ./build.sh dev       only what "code --extensionDevelopmentPath=extension" needs
#   ./build.sh test      build, and run all tests (they need Chrome, tmux, docker or podman for the app, and an editor)
#   ./build.sh clean     remove what the builds made here (not the packages)
#
# With docker or podman, on Linux on x86-64, the program in the packages also runs on older systems: Ubuntu 22.04, Debian 12, and newer ones.
# Without them it needs a glibc as new as the one here.
#
# Options:
#   --with DIR   the plugins and bundles of another package, too, such as pparse-models. It has to be built
#   --name NAME  what the file in dist/ is called, instead of pparse-view
#   --out DIR    where it goes, instead of dist/ of pparse (or DIST)
set -euo pipefail
CALLER=$PWD
cd "$(dirname "$(realpath "${BASH_SOURCE[0]}")")"

die() { printf 'build: %s\n' "$*" >&2; exit 1; }
usage() { sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' build.sh; }

what="" out="" name=pparse-view packages=("$(realpath ..)")
while [ $# -gt 0 ]; do
    case "$1" in
        -h | --help) usage; exit 0 ;;
        --with)
            with=$(cd "$CALLER" && realpath "${2:-.}")
            [ -d "$with/rust" ] || die "--with needs the folder of a package"
            packages+=("$with"); shift ;;
        --name) [ -n "${2:-}" ] || die "--name needs a name"; name=$2; shift ;;
        --out) [ -n "${2:-}" ] || die "--out needs a directory"; out=$2; shift ;;
        vsix | app | dev | test | clean) [ -z "$what" ] || die "one thing at a time"; what=$1 ;;
        *) die "unknown argument: $1 (see --help)" ;;
    esac
    shift
done
[ -n "$what" ] || { usage; exit 2; }
out=${out:-${DIST:-$PWD/../dist}}
# --out is relative to where the script was called from.
case "$out" in /*) ;; *) out=$CALLER/$out ;; esac

if [ "$what" = clean ]; then
    rm -rf rust/target app/target app/dist extension/dist outputs
    exit 0
fi

. ./container.sh
for c in cargo node npm; do command -v "$c" >/dev/null || die "$c not found"; done
# What npm downloads is kept, too: in the cache of the repository that pparse is in, or in its own.
[ -e ../../../scripts/cache-env.sh ] && cache=$(realpath ../../..)/cache || cache=$(realpath ..)/cache
export npm_config_cache=${npm_config_cache:-${PPARSE_CACHE:-$cache}/npm}

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) target=linux-x64 so=so ;;
    Linux-aarch64) target=linux-arm64 so=so ;;
    Darwin-x86_64) target=darwin-x64 so=dylib ;;
    Darwin-arm64) target=darwin-arm64 so=dylib ;;
    *) die "no build for $(uname -s) on $(uname -m) yet" ;;
esac

for p in "${packages[@]}"; do
    compgen -G "$p/rust/target/release/libpparse_plugin_*.$so" >/dev/null || die "the plugins of $p are not built: ./do build there"
done

echo "==> program"
# From its folder, where rust-toolchain.toml says which Rust.
(cd rust && cargo build --release --locked)
program=rust/target/release/pparse-view oldest=""
if [ "$what" = vsix ] || [ "$what" = app ]; then
    if [ "$target" = linux-x64 ] && [ -n "$PPARSE_CONTAINER_ENGINE" ]; then
        # Once more for the package, on an older system: a program takes the newest functions of the glibc it is built with.
        echo "==> program for older systems"
        rust/portable.sh
        program=rust/target/portable/release/pparse-view oldest=2.35
    else
        echo "No docker or podman, or not Linux on x86-64: the program in the package is the one for this machine."
    fi
fi
echo "==> views and extension"
# Again only when what is wanted has changed.
if [ ! -f node_modules/.package-lock.json ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
    npm ci --prefer-offline --no-audit --no-fund
    touch node_modules/.package-lock.json
fi
rm -rf extension/dist
npm run -s check
npm run -s build

if [ "$what" = test ] || [ "$what" = app ]; then
    if [ -n "$PPARSE_CONTAINER_ENGINE" ] && [ "$target" = linux-x64 ]; then
        echo "==> app"
        app/run.sh build
    elif [ "$what" = app ]; then
        die "the app is built with docker or podman, on Linux on x86-64 only as yet"
    fi
fi
if [ "$what" = test ]; then
    echo "==> tests"
    ./run-tests.sh
    npm test --silent
    if [ -x app/target/release/pparse-view-app ] && [ -n "$PPARSE_CONTAINER_ENGINE" ]; then app/run.sh test; else echo "SKIPPED: the native app (no docker or podman)"; fi
    node extension/test/editor.mjs
fi

# The program and all plugins into a folder.
fill() {
    mkdir -p "$1/plugins"
    cp -L "$program" "$1/"
    for p in "${packages[@]}"; do
        for f in "$p/rust/target/release/libpparse_plugin_"*."$so"; do
            # These two are for the tests of pparse.
            case "$f" in *_conformance.* | *_example.*) ;; *) cp -L "$f" "$1/plugins/" ;; esac
        done
        # A bundle is more than one file: the schemas lie beside it, and without them it is left out.
        [ ! -d "$p/bundles" ] || cp -L "$p/bundles/"* "$1/plugins/"
    done
    # The licenses of others: of the crates here, and of what comes with the plugins.
    local of=(--rust rust); [ "$what" != app ] || of+=(--rust app)
    for p in "${packages[@]}"; do of+=(--package "$p"); done
    python3 ../tools/licenses.py "$1/LICENSES-THIRD-PARTY.txt" "${of[@]}"
    # What goes into the package has to run: with nothing but its own plugins it opens a zip in a tar in a gzip.
    printf '%s\n' '{"ask":"go","positions":[0,2,0,0]}' |
        env -u PPARSE_PLUGINS "$1/pparse-view" ask fixtures/run.tar.gz |
        grep -q '"codec":"zip"' || die "the packed program does not read the sample"
    # And all plugins and bundles have to load.
    local said; said=$(echo '{"ask":"attach"}' | env -u PPARSE_PLUGINS "$1/pparse-view" ask ../fixtures/plain.onnx)
    case "$said" in *'"skipped":[]'*) ;; *) die "plugins of the package do not load: $said" ;; esac
    [ ! -e "$1/plugins/onnx.pparse-bundle" ] || case "$said" in *'"formats":["onnx"'*) ;; *) die "the packed program does not read ONNX: $said" ;; esac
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
    file=$(realpath "$out")/$name-$version-$target.tar.gz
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

vsix=$(realpath "$out")/$name-$version-$target.vsix
(cd "$stage" && "$OLDPWD/node_modules/.bin/vsce" package --no-dependencies --allow-missing-repository --skip-license --target "$target" --out "$vsix")
echo "$(realpath "$vsix")"

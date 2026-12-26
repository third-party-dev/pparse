#!/usr/bin/env bash
# Builds pparse-view for the machine that this runs on.
#
#   ./build.sh           the same as vsix
#   ./build.sh vsix      the VS Code extension, with the program and all plugins and bundles of pparse in it
#   ./build.sh dev       only what "code --extensionDevelopmentPath=extension" needs
#   ./build.sh test      build, and run all tests (they need Chrome, and an editor for the last one)
#   ./build.sh clean     remove what the builds made here (not the VSIX)
#
# Options:
#   --plugins    build the plugins of pparse and pparse-models first (slow); else those that are there are taken
#   --out DIR    where the VSIX goes, instead of dist/ at the top of the repository (or DIST)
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
        vsix | dev | test | clean) [ -z "$what" ] || die "one thing at a time"; what=$1 ;;
        *) die "unknown argument: $1 (see --help)" ;;
    esac
    shift
done
what=${what:-vsix}
out=${out:-${DIST:-$PWD/../../dist}}
# --out is relative to where the script was called from.
case "$out" in /*) ;; *) out=$CALLER/$out ;; esac

if [ "$what" = clean ]; then
    rm -rf rust/target extension/dist outputs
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
echo "==> views and extension"
# Again only when what is wanted has changed.
if [ ! -f node_modules/.package-lock.json ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
    npm ci --no-audit --no-fund
    touch node_modules/.package-lock.json
fi
rm -rf extension/dist
npm run -s check
npm run -s build

if [ "$what" = test ]; then
    echo "==> tests"
    ./run-tests.sh
    npm test --silent
    node extension/test/editor.mjs
fi
[ "$what" = vsix ] || exit 0

echo "==> vsix"
# Put together in a folder of its own, so that nothing old gets in, and the extension in development goes on using the builds.
stage=$PWD/outputs/vsix
rm -rf "$stage"
mkdir -p "$stage/bin/plugins" "$out"
cp -R extension/package.json extension/README.md extension/dist "$stage/"
cp -L rust/target/release/pparse-view "$stage/bin/"
echo '*.vsix' > "$stage/.vscodeignore"
for p in pparse pparse-models; do
    for f in "../$p/rust/target/release/libpparse_plugin_"*."$so"; do
        # These two are for the tests of pparse.
        case "$f" in *_conformance.* | *_example.*) ;; *) cp -L "$f" "$stage/bin/plugins/" ;; esac
    done
    [ ! -d "../$p/bundles" ] || find "../$p/bundles" -name '*.pparse-bundle' -exec cp -L {} "$stage/bin/plugins/" \;
done
# What goes into the package has to run: with nothing but its own plugins it opens a zip in a tar in a gzip.
printf '%s\n' '{"ask":"go","positions":[0,2,0,0]}' |
    env -u PPARSE_PLUGINS "$stage/bin/pparse-view" ask fixtures/run.tar.gz --plugins "$stage/bin/plugins" |
    grep -q '"codec":"zip"' || die "the packed program does not read the sample"

version=$(node -p 'require("./extension/package.json").version')
vsix=$out/pparse-view-$version-$target.vsix
(cd "$stage" && "$OLDPWD/node_modules/.bin/vsce" package --no-dependencies --allow-missing-repository --skip-license --target "$target" --out "$vsix")
if [ "$so" = so ] && command -v objdump >/dev/null; then
    libc=$(objdump -T "$stage/bin/pparse-view" "$stage"/bin/plugins/*.so 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -n 1)
    echo "It needs ${libc/_/ } or newer where it runs."
fi
echo "$(realpath "$vsix")"

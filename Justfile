# The recipes that every package has (build, test, test-full, package), and pparse's own.

default:
    @./do --list

# The command and every plugin, native and as WebAssembly, into rust/target, and pparse-view, into view/rust/target. If there is a .config (menuconfig, defconfig), what it says,
# into outputs/configured/out. Needs only Rust and Python. --debug: debug builds of the plain ones, into target/debug.
build *args:
    @./tools/rust.sh sh -c 'if [ -f .config ] && [ $# = 0 ]; then exec ./buildconfig/buildconfig.py build; else exec ./tools/build.sh "$@"; fi' sh {{args}}

# Only what .config says.
configured:
    @./tools/rust.sh ./buildconfig/buildconfig.py build

# Fast by default (see tools/test.sh); `just test-full` adds the truncation sweeps and two-host runs.
test:
    @./tools/rust.sh ./tools/test.sh

test-full:
    @./tools/rust.sh ./tools/test.sh --full

# Only these plugins, while working on them: tools/quick.py
quick *names:
    @./tools/rust.sh python3 tools/quick.py {{names}}

# The build options as a menu: which plugins, inside the binary or beside it, and what the host can do.
menuconfig:
    ./buildconfig/buildconfig.py menuconfig

guiconfig:
    ./buildconfig/buildconfig.py guiconfig

# Start from a preset; without a name, lists them.
defconfig PRESET="":
    ./buildconfig/buildconfig.py defconfig {{PRESET}}

# What is given away, in dist/ (or DIST): the commands with all plugins, the wheel, and the manual (MANUAL=no: without it).
package:
    @./tools/rust.sh ./tools/package.sh

# The VS Code extension with pparse-view and the plugins here, in dist/ (or DIST). Needs node; view/build.sh says more.
build-vsix *args:
    @./tools/rust.sh sh -c './tools/build.sh && exec ./view/build.sh vsix "$@"' sh {{args}}

# The native app of pparse-view, in dist/ (or DIST). Needs node, and docker or podman.
build-app *args:
    @./tools/rust.sh sh -c './tools/build.sh && exec ./view/build.sh app "$@"' sh {{args}}

# The tests of pparse-view's session and terminal views, after a build; ./view/build.sh test has all.
test-view:
    @./tools/rust.sh ./view/run-tests.sh

fuzz TARGET SECONDS="60":
    @./tools/rust.sh rust/fuzz/run.sh {{TARGET}} {{SECONDS}}

validate:
    ./spec/tools/run-validation.sh

wasm-profile:
    ./rust/tools/wasm-profile/run.sh

# The book of this package, in outputs/manual, with docpub: tools/docpub.sh says where that is looked for. TARGETS=pdf,web,epub,info,llms chooses formats.
docs:
    tools/docpub.sh build --manifest docs/manual-next/pparse.yml --targets "${TARGETS:-pdf,web,epub}"

# The version in every file that has it (tools/versions.txt): major, minor, patch or a version, with --dry-run to only look.
bump-version *args:
    @python3 tools/bump_version.py {{args}}

# What was built and is not in dist/: where it is, how old, and whether its source is newer. Builds nothing; --missing shows the rest, too.
show-built *args:
    @python3 tools/show_built.py {{args}}

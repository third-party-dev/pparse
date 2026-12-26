# The recipes that every package has (build, test, test-full, package), and pparse's own.

default:
    @../../do --list

# Builds what `just menuconfig` chose, into outputs/configured/out; if nothing was chosen, the whole workspace.
build:
    ./buildconfig/buildconfig.py build

# Fast by default (see tools/test.sh); `just test-full` adds the truncation sweeps and two-host runs.
test:
    ./tools/test.sh

test-full:
    ./tools/test.sh --full

# Only these plugins, while working on them: tools/quick.py
quick *names:
    python3 tools/quick.py {{names}}

# The build options as a menu: which plugins, inside the binary or beside it, and what the host can do.
menuconfig:
    ./buildconfig/buildconfig.py menuconfig

guiconfig:
    ./buildconfig/buildconfig.py guiconfig

# Start from a preset; without a name, lists them.
defconfig PRESET="":
    ./buildconfig/buildconfig.py defconfig {{PRESET}}

package:
    ./tools/package.sh

fuzz TARGET SECONDS="60":
    rust/fuzz/run.sh {{TARGET}} {{SECONDS}}

validate:
    ./spec/tools/run-validation.sh

wasm-profile:
    ./rust/tools/wasm-profile/run.sh

# The book of this package, in outputs/manual, with docpub (the package beside this one). TARGETS=pdf,web,epub,info chooses formats.
docs:
    ../docpub/bin/docpub build --manifest docs/manual-next/pparse.yml --targets "${TARGETS:-pdf,web,epub}"

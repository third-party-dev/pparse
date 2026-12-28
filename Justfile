# The recipes of pparse-view: build.sh says what each kind of build is and needs.

default:
    @./do --list

# The VS Code extension; or app, dev, clean, and options (./build.sh --help).
build *args:
    ./build.sh {{args}}

test *args:
    ./run-tests.sh {{args}}

#!/bin/sh
# The tests of the session: ./run-tests.sh. They need the release plugins of pparse. The test programs run side by side; `tui` needs tmux.
set -eu
cd "$(dirname "$0")/rust"
cargo test --no-run 2>&1 | grep -E '^(error|warning)|-->' && exit 1
out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
pids=""; status=0
for t in session server tui; do cargo test -q --test "$t" > "$out/$t" 2>&1 & pids="$pids $!"; done
cargo test -q --lib > "$out/lib" 2>&1 & pids="$pids $!"
for p in $pids; do wait "$p" || status=1; done
grep -hE 'test result|SKIPPED|panicked|FAILED|assert|left:|right:|: ' "$out"/* || true
exit $status

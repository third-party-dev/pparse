#!/bin/sh
# Usage: run.sh <target> [seconds]     targets: cbor, msg, plugin_step, inflate, hunt_matcher, hunt_judge
# Needs cargo-fuzz (`cargo install cargo-fuzz`) and a nightly toolchain (`rustup toolchain install nightly`).
# Corpus and any crashing inputs land in fuzz/corpus/<target> and fuzz/artifacts/<target>.
set -eu
cd "$(dirname "$0")"
target=${1:?usage: run.sh <cbor|msg|plugin_step|inflate|hunt_matcher|hunt_judge> [seconds]}
seconds=${2:-60}
exec cargo +nightly fuzz run "$target" -- -max_total_time="$seconds" -rss_limit_mb=2048

# Test-only image for the pparse WASM profile check (spec/wasm-profile.md).
# Pins: Rust 1.95.0, Debian bookworm clang/lld, wasmi 2.0.6, wasmtime 48.0.12,
# wat 1.264.0 (checker/Cargo.lock). None of these enter the pparse workspace.
FROM rust:1.95.0-bookworm
RUN rustup target add wasm32-unknown-unknown wasm32v1-none \
    && apt-get update && apt-get install -y --no-install-recommends clang lld python3 \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /check
COPY checker/ checker/
RUN cd checker && cargo build --release --locked
COPY plugin.rs plugin.c features.py check.sh ./
CMD ["sh", "/check/check.sh"]

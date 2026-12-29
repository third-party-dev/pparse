# What pparse-view needs to be built for older Linux systems, and the native app at all. The sources and the crates are mounted: ../run.sh.
FROM docker.io/library/rust:1.95.0-bookworm@sha256:4c2fd73ef19c5ef9d54bee03b06b2839a392604fbfcd578ed948b71b37c1d7fb
RUN apt-get update && apt-get install -y --no-install-recommends libwebkit2gtk-4.1-dev libgtk-3-dev && rm -rf /var/lib/apt/lists/*

# What the native app needs to be built (`build`) and tested (`test`) on Linux. The sources and the crates are mounted: ../build.sh.
FROM rust:1.95.0-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends libwebkit2gtk-4.1-dev libgtk-3-dev && rm -rf /var/lib/apt/lists/*

FROM node:22-bookworm-slim AS test
RUN apt-get update && apt-get install -y --no-install-recommends libwebkit2gtk-4.1-0 webkit2gtk-driver xvfb xauth xdotool imagemagick fonts-dejavu-core dbus && rm -rf /var/lib/apt/lists/*

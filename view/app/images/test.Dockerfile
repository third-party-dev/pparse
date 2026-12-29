# What the tests of the native app need: ../run.sh.
FROM docker.io/library/node:22-bookworm-slim@sha256:3f85f6ebae3420802287ac84c5d8f12390b5b594d1348c23940151ea59a2e3e6
RUN apt-get update && apt-get install -y --no-install-recommends libwebkit2gtk-4.1-0 webkit2gtk-driver xvfb xauth xdotool imagemagick fonts-dejavu-core dbus && rm -rf /var/lib/apt/lists/*

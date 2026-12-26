# Test-only image for spec validation (spec/tools/validate.py).
# CDDL validator: the Ruby cddl gem 0.12.14, gems pinned by cddl-ruby/Gemfile.lock.
# Nothing here enters the pparse workspace or runtime packages.
# (The Rust cddl 0.10.7 tool was replaced: its CLI exits 0 on validation
# failures, and its library accepts wrong tag contents inside type choices.)
FROM ruby:3.3-slim-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends python3 \
    && rm -rf /var/lib/apt/lists/*
COPY cddl-ruby/Gemfile cddl-ruby/Gemfile.lock /opt/cddl/
ENV BUNDLE_GEMFILE=/opt/cddl/Gemfile BUNDLE_FROZEN=true
RUN bundle install && printf '#!/bin/sh\nexec bundle exec cddl "$@"\n' > /usr/local/bin/pparse-cddl \
    && chmod 755 /usr/local/bin/pparse-cddl
WORKDIR /spec
ENTRYPOINT ["python3", "/spec/tools/validate.py"]

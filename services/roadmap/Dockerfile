# syntax=docker/dockerfile:1.7
#
# The roadmap service: the binary `windmill-roadmap` on a slim Debian, run as a user of its own. The context is
# services/roadmap, and the sync-server library its crates build against comes as the named context `sync`:
#   docker build --build-context sync=packages/sync --build-arg SENTRY_RELEASE="$(git rev-parse HEAD)" \
#     -t windmill-roadmap services/roadmap

########################  build  ########################
# The Rust release rust-toolchain.toml pins. The check below fails the build when the two differ.
FROM rust:1.99.1-slim-trixie AS build

COPY rust-toolchain.toml /pinned/rust-toolchain.toml
RUN grep -qxF "channel = \"${RUST_VERSION}\"" /pinned/rust-toolchain.toml \
 || { echo "the image's Rust ${RUST_VERSION} is not the release rust-toolchain.toml pins" >&2; exit 1; }

# The service's crates name the library's by their paths in the repository, so both sit where they do there.
# The library's crates embed its migrations at compile time.
COPY --from=sync Cargo.toml /src/packages/sync/Cargo.toml
COPY --from=sync crates /src/packages/sync/crates
WORKDIR /src/services/roadmap
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/services/roadmap/target \
    cargo build --release --locked --bin windmill-roadmap \
 && cp target/release/windmill-roadmap /usr/local/bin/windmill-roadmap

########################  runtime  ########################
# The builder's Debian release, so the binary finds the glibc it linked against. ca-certificates lets Sentry's
# TLS verify its certificate; curl serves the health check.
FROM debian:trixie-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10004 --no-create-home --shell /usr/sbin/nologin windmill-roadmap

COPY --from=build /usr/local/bin/windmill-roadmap /usr/local/bin/windmill-roadmap

ARG SENTRY_RELEASE=
ENV SENTRY_RELEASE=${SENTRY_RELEASE} \
    ROADMAP_PUBLIC_ADDRESS=0.0.0.0:8086 \
    ROADMAP_INTERNAL_ADDRESS=0.0.0.0:8087
EXPOSE 8086 8087

USER windmill-roadmap

# The internal listener's /health on the container's own address, at the port ROADMAP_INTERNAL_ADDRESS names at
# run time. It answers ready only while the database answers.
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s --retries=6 \
  CMD curl -fsS "http://127.0.0.1:${ROADMAP_INTERNAL_ADDRESS##*:}/health" | grep -qxF '{"status":"ready"}'

CMD ["windmill-roadmap"]

# syntax=docker/dockerfile:1.7
#
# The journal service: the binary `windmill-journal` on a slim Debian, run as a user of its own, beside `journal-copy`, the
# one-off copy of journal's data that Ops · roadmap copy runs on the day of the switch. The context is services/journal; the
# sync-server library its crates build against comes as the named context `sync`, what every product's service shares as
# `service`, journal's own rules as `products`, and the contract whose rails registry the binding embeds as `contract`:
#   docker build --build-context sync=packages/sync --build-context service=packages/service \
#     --build-context products=packages/products --build-context contract=packages/api-contract \
#     --build-arg SENTRY_RELEASE="$(git rev-parse HEAD)" -t windmill-journal services/journal

########################  build  ########################
# The Rust release rust-toolchain.toml pins. The check below fails the build when the two differ.
FROM rust:1.99.1-slim-trixie AS build

COPY rust-toolchain.toml /pinned/rust-toolchain.toml
RUN grep -qxF "channel = \"${RUST_VERSION}\"" /pinned/rust-toolchain.toml \
 || { echo "the image's Rust ${RUST_VERSION} is not the release rust-toolchain.toml pins" >&2; exit 1; }

# The service's crates name the packages' by their paths in the repository, so all sit where they do there.
# The library's crates embed its migrations at compile time, and the binding embeds the rails registry.
COPY --from=sync Cargo.toml /src/packages/sync/Cargo.toml
COPY --from=sync crates /src/packages/sync/crates
COPY --from=service Cargo.toml /src/packages/service/Cargo.toml
COPY --from=service crates /src/packages/service/crates
COPY --from=products Cargo.toml /src/packages/products/Cargo.toml
COPY --from=products crates/journal /src/packages/products/crates/journal
COPY --from=contract journal/sync/journal.registry.json /src/packages/api-contract/journal/sync/journal.registry.json
WORKDIR /src/services/journal
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY tools ./tools
COPY migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/services/journal/target \
    cargo build --release --locked --bin windmill-journal --bin journal-copy \
 && cp target/release/windmill-journal target/release/journal-copy /usr/local/bin/

########################  runtime  ########################
# The builder's Debian release, so the binary finds the glibc it linked against. ca-certificates lets Sentry's
# TLS verify its certificate; curl serves the health check.
FROM debian:trixie-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10005 --no-create-home --shell /usr/sbin/nologin windmill-journal

COPY --from=build /usr/local/bin/windmill-journal /usr/local/bin/journal-copy /usr/local/bin/

# glibc gives threads arenas of their own and each keeps what it freed: two, so that what one answer gave back the next
# takes, and the container's sum of memory holds (RUNBOOK.md, "Memory").
ENV MALLOC_ARENA_MAX=2

ARG SENTRY_RELEASE=
ENV SENTRY_RELEASE=${SENTRY_RELEASE} \
    JOURNAL_PUBLIC_ADDRESS=0.0.0.0:8090 \
    JOURNAL_INTERNAL_ADDRESS=0.0.0.0:8091
EXPOSE 8090 8091

USER windmill-journal

# The internal listener's /health where JOURNAL_INTERNAL_ADDRESS has it listen at run time: the deployment binds it to
# the container's name on one network, so 127.0.0.1 does not reach it. It answers ready only while the database answers.
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s --retries=6 \
  CMD curl -fsS "http://${JOURNAL_INTERNAL_ADDRESS}/health" | grep -qxF '{"status":"ready"}'

CMD ["windmill-journal"]

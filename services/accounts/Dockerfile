# syntax=docker/dockerfile:1.7
#
# The accounts service: the binary `windmill-accounts` on a slim Debian, run as a user of its own. The context is
# services/accounts; the sync-server library its crates build against comes as the named context `sync`, and what every
# product's service shares as `service`:
#   docker build --build-context sync=packages/sync --build-context service=packages/service \
#     --build-arg SENTRY_RELEASE="$(git rev-parse HEAD)" -t windmill-accounts services/accounts

########################  build  ########################
# The Rust release rust-toolchain.toml pins. The check below fails the build when the two differ.
FROM rust:1.99.1-slim-trixie AS build

COPY rust-toolchain.toml /pinned/rust-toolchain.toml
RUN grep -qxF "channel = \"${RUST_VERSION}\"" /pinned/rust-toolchain.toml \
 || { echo "the image's Rust ${RUST_VERSION} is not the release rust-toolchain.toml pins" >&2; exit 1; }

# The service's crates name the packages' by their paths in the repository, so all sit where they do there.
# The library's crates embed its migrations at compile time, as the storage crate embeds the service's.
COPY --from=sync Cargo.toml /src/packages/sync/Cargo.toml
COPY --from=sync crates /src/packages/sync/crates
COPY --from=service Cargo.toml /src/packages/service/Cargo.toml
COPY --from=service crates /src/packages/service/crates
WORKDIR /src/services/accounts
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/services/accounts/target \
    cargo build --release --locked --bin windmill-accounts \
 && cp target/release/windmill-accounts /usr/local/bin/

########################  runtime  ########################
# The builder's Debian release, so the binary finds the glibc it linked against. ca-certificates lets the calls to Apple,
# Google, the mail service and Sentry verify who answers; curl serves the health check.
FROM debian:trixie-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10007 --no-create-home --shell /usr/sbin/nologin windmill-accounts

COPY --from=build /usr/local/bin/windmill-accounts /usr/local/bin/

ARG SENTRY_RELEASE=
ENV SENTRY_RELEASE=${SENTRY_RELEASE} \
    PORT=8080 \
    WINDMILL_INTERNAL_ADDRESS=0.0.0.0:8081
EXPOSE 8080 8081

USER windmill-accounts

CMD ["windmill-accounts"]

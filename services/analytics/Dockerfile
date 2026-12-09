# syntax=docker/dockerfile:1.7
FROM rust:1.99.1-slim-trixie AS build
COPY rust-toolchain.toml /pinned/rust-toolchain.toml
RUN grep -qxF "channel = \"${RUST_VERSION}\"" /pinned/rust-toolchain.toml
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bin analytics \
 && cp target/release/analytics /usr/local/bin/analytics

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10003 --no-create-home --shell /usr/sbin/nologin analytics
COPY --from=build /usr/local/bin/analytics /usr/local/bin/analytics
# The rules the service alerts on: it reads config/rules.toml from its working directory at start.
WORKDIR /srv/analytics
COPY config/rules.toml config/rules.toml
ARG SENTRY_RELEASE=
ENV SENTRY_RELEASE=${SENTRY_RELEASE}
USER analytics
HEALTHCHECK --interval=10s --timeout=3s --start-period=30s --retries=3 CMD ["analytics", "health"]
CMD ["analytics"]

# syntax=docker/dockerfile:1.7
#
# The agents' gateway: the binary `windmill-agents-gateway` on a slim Debian, run as a user of its own. The context is
# services/agents-gateway; the sync-server library comes as the named context `sync`, and what every product's service
# shares as `service`:
#   docker build --build-context sync=packages/sync --build-context service=packages/service \
#     --build-arg SENTRY_RELEASE="$(git rev-parse HEAD)" -t windmill-agents-gateway services/agents-gateway

########################  build  ########################
# The Rust release rust-toolchain.toml pins. The check below fails the build when the two differ.
FROM rust:1.99.1-slim-trixie AS build

COPY rust-toolchain.toml /pinned/rust-toolchain.toml
RUN grep -qxF "channel = \"${RUST_VERSION}\"" /pinned/rust-toolchain.toml \
 || { echo "the image's Rust ${RUST_VERSION} is not the release rust-toolchain.toml pins" >&2; exit 1; }

# The gateway names the packages' crates by their paths in the repository, so all sit where they do there.
COPY --from=sync Cargo.toml /src/packages/sync/Cargo.toml
COPY --from=sync crates /src/packages/sync/crates
COPY --from=service Cargo.toml /src/packages/service/Cargo.toml
COPY --from=service crates /src/packages/service/crates
WORKDIR /src/services/agents-gateway
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/services/agents-gateway/target \
    cargo build --release --locked --bin windmill-agents-gateway \
 && cp target/release/windmill-agents-gateway /usr/local/bin/

########################  runtime  ########################
# The builder's Debian release, so the binary finds the glibc it linked against. ca-certificates lets Sentry's
# TLS verify its certificate; curl serves the health check.
FROM debian:trixie-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10006 --no-create-home --shell /usr/sbin/nologin windmill-agents

COPY --from=build /usr/local/bin/windmill-agents-gateway /usr/local/bin/

# glibc gives threads arenas of their own and each keeps what it freed: two, so that what an exchange gave back serves the next.
ENV MALLOC_ARENA_MAX=2

ARG SENTRY_RELEASE=
ENV SENTRY_RELEASE=${SENTRY_RELEASE} \
    AGENTS_GATEWAY_ADDRESS=0.0.0.0:8092
EXPOSE 8092

USER windmill-agents

# It answers while the gateway serves, whatever the services behind it do.
HEALTHCHECK --interval=10s --timeout=3s --start-period=5s --retries=6 \
  CMD curl -fsS "http://${AGENTS_GATEWAY_ADDRESS}/health" | grep -qxF '{"status":"ready"}'

CMD ["windmill-agents-gateway"]

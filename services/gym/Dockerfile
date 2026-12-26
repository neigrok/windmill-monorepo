# syntax=docker/dockerfile:1.7
#
# The gym service: the binary `windmill-gym` on a slim Debian, run as a user of its own, beside `gym-copy`, the one-off copy
# of gym's data that Ops · roadmap copy runs on the day of the switch. The context is services/gym; the sync-server library
# its crates build against comes as the named context `sync`, what every product's service shares as `service`, gym's own
# rules as `products`, and the contract whose registry, tools and movements the crates embed as `contract`:
#   docker build --build-context sync=packages/sync --build-context service=packages/service \
#     --build-context products=packages/products --build-context contract=packages/api-contract \
#     --build-arg SENTRY_RELEASE="$(git rev-parse HEAD)" -t windmill-gym services/gym

########################  build  ########################
# The Rust release rust-toolchain.toml pins. The check below fails the build when the two differ.
FROM rust:1.99.1-slim-trixie AS build

COPY rust-toolchain.toml /pinned/rust-toolchain.toml
RUN grep -qxF "channel = \"${RUST_VERSION}\"" /pinned/rust-toolchain.toml \
 || { echo "the image's Rust ${RUST_VERSION} is not the release rust-toolchain.toml pins" >&2; exit 1; }

# The service's crates name the packages' by their paths in the repository, so all sit where they do there.
# The library's crates embed its migrations at compile time, and the service's its registry, its tools and its movements.
COPY --from=sync Cargo.toml /src/packages/sync/Cargo.toml
COPY --from=sync crates /src/packages/sync/crates
COPY --from=service Cargo.toml /src/packages/service/Cargo.toml
COPY --from=service crates /src/packages/service/crates
COPY --from=products Cargo.toml /src/packages/products/Cargo.toml
COPY --from=products crates/gym /src/packages/products/crates/gym
COPY --from=contract gym/sync/gym.registry.json /src/packages/api-contract/gym/sync/gym.registry.json
COPY --from=contract gym/catalog-3.json gym/movements.json /src/packages/api-contract/gym/
WORKDIR /src/services/gym
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY tools ./tools
COPY migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/services/gym/target \
    cargo build --release --locked --bin windmill-gym --bin gym-copy \
 && cp target/release/windmill-gym target/release/gym-copy /usr/local/bin/

########################  runtime  ########################
# The builder's Debian release, so the binary finds the glibc it linked against. ca-certificates lets Sentry's
# TLS verify its certificate; curl serves the health check. The zones a reader's months are counted in are in the binary.
FROM debian:trixie-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10005 --no-create-home --shell /usr/sbin/nologin windmill-gym

COPY --from=build /usr/local/bin/windmill-gym /usr/local/bin/gym-copy /usr/local/bin/

# glibc gives threads arenas of their own and each keeps what it freed: one, so that what a read of a whole log gave back
# the next takes, and the container's sum of memory holds (RUNBOOK.md, "Memory").
ENV MALLOC_ARENA_MAX=1

ARG SENTRY_RELEASE=
ENV SENTRY_RELEASE=${SENTRY_RELEASE} \
    GYM_PUBLIC_ADDRESS=0.0.0.0:8088 \
    GYM_INTERNAL_ADDRESS=0.0.0.0:8089
EXPOSE 8088 8089

USER windmill-gym

# The internal listener's /health where GYM_INTERNAL_ADDRESS has it listen at run time: the deployment binds it to the
# container's name on one network, so 127.0.0.1 does not reach it. It answers ready only while the database answers.
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s --retries=6 \
  CMD curl -fsS "http://${GYM_INTERNAL_ADDRESS}/health" | grep -qxF '{"status":"ready"}'

CMD ["windmill-gym"]

# syntax=docker/dockerfile:1.7
#
# Windmill backend image. windmill_server (:8080) is the only service the compose file starts — it
# serves REST, the collab socket and MCP from one process. windmill_mcp_http (:8090) is the
# standalone MCP transport, carried here so a local or single-purpose run has it
# (deploy/docker-compose.yml, where the retired `mcp` service is noted).
#
# The build boundary lives here: Drogon and libpqxx are the messy vendor deps, so we
# resolve them once in a fat builder and ship a slim runtime that carries the
# service binaries, the schema, and their shared libraries.
#
# The context is backend/, so the build receives the complete API contract package as a second, named
# context. The builder carries every fixture family that the compiled code and tests can read:
#   docker buildx build --build-context contract=packages/api-contract backend

########################  builder  ########################
# Ubuntu 22.04, the runtime stage's own userland, so glibc/libstdc++ ABI matches exactly.
FROM ubuntu:22.04 AS build

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl git cmake make g++ ccache pkg-config python3 \
      libjsoncpp-dev uuid-dev zlib1g-dev libssl-dev libc-ares-dev libbrotli-dev \
      libpq-dev libcurl4-openssl-dev postgresql-client \
 && rm -rf /var/lib/apt/lists/*

# Drogon, its pinned release with the patches in third_party/drogon, built by the same script the CMake configure runs
# and in a layer of its own: it rebuilds only when the pin (drogon.cmake), a patch, or a layer above it changes (a new
# ubuntu:22.04 or its apt packages). The configure below finds it in place.
COPY third_party/drogon/drogon.cmake /src/third_party/drogon/drogon.cmake
COPY third_party/drogon/patches /src/third_party/drogon/patches
RUN cmake -DWM_DROGON_PREFIX=/opt/drogon -P /src/third_party/drogon/drogon.cmake

# apt's libpqxx on 22.04 is 6.4 and exposes only pkg-config — the build's
# find_package(libpqxx CONFIG) can't see it. Build libpqxx 7.x from source: it installs
# libpqxxConfig.cmake and the libpqxx::pqxx target, matching the Homebrew dev environment.
ARG LIBPQXX_VERSION=7.10.1
RUN git clone --depth 1 --branch "${LIBPQXX_VERSION}" https://github.com/jtv/libpqxx /tmp/libpqxx \
 && cmake -S /tmp/libpqxx -B /tmp/libpqxx/build \
      -DCMAKE_BUILD_TYPE=Release \
      -DBUILD_SHARED_LIBS=OFF \
      -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
      -DSKIP_BUILD_TEST=ON \
 && cmake --build /tmp/libpqxx/build -j"$(nproc)" \
 && cmake --install /tmp/libpqxx/build \
 && rm -rf /tmp/libpqxx

WORKDIR /src
COPY . .
COPY --from=contract / /contract/

# Configure once, then build the two service binaries, the probe server the sync conformance runs against, the offline
# tools and every test suite. Every suite ctest registers must be listed, or ctest fails on a missing executable, not a
# red test. ccache keeps its objects in a cache mount, which no layer carries and Backend CI keeps between runs
# (.github/workflows/backend.yml), so a rebuild compiles only what its change reaches; the statistics it prints last
# are this build's own.
RUN --mount=type=cache,id=backend-ccache,target=/root/.cache/ccache \
    ccache --zero-stats \
 && cmake -S . -B build -DCMAKE_BUILD_TYPE=Release -DWM_API_CONTRACT_DIR=/contract -DWM_DROGON_PREFIX=/opt/drogon \
      -DCMAKE_C_COMPILER_LAUNCHER=ccache -DCMAKE_CXX_COMPILER_LAUNCHER=ccache \
 && CCACHE_MAXSIZE=1G cmake --build build -j"$(nproc)" \
      --target windmill_server windmill_server_test_clock windmill_mcp windmill_mcp_http windmill_server_probe \
               windmill_rotate_sync_epoch windmill_resum_sync_digests windmill_subtree_inventory windmill_roadmap_adopt \
               windmill_domain_tests windmill_mcp_tests windmill_adapters_tests windmill_sync_tests \
 && ccache --show-stats
RUN python3 deploy/sync_compatibility.py metadata /contract/sync build/sync-compatibility.json

# Belt and braces: prove the binaries exist before we carry them to the runtime stage.
RUN test -x build/windmill_server && test -x build/windmill_mcp_http

# The probe is the sync engine's test and dev product: it must never ship. No shipped binary that binds the
# engine links probe code, and the runtime stage carries schema.sql, never probe.sql.
RUN ! nm -C build/windmill_server build/windmill_mcp_http build/windmill_resum_sync_digests build/windmill_roadmap_adopt \
  | grep -q 'wm::probe::'

########################  test  ########################
# Every suite ctest registers, side by side, with no database beside them, so their Postgres cases skip (RUNNING.md
# §7). The runtime stage takes its files from this stage, so a red suite fails the image.
FROM build AS test
RUN ctest --test-dir build --output-on-failure -j"$(nproc)"

########################  runtime  ########################
# Same Ubuntu 22.04 userland as the builder, so glibc/libstdc++ ABI matches exactly.
# Drogon and libpqxx are statically linked into the binaries; these are the shared libraries
# they still resolve at runtime (jsoncpp, tls, postgres, compression, dns, uuid, and curl's
# own, which the curl package brings) — the exact set ldd reports against the built binary.
FROM ubuntu:22.04 AS runtime

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      libjsoncpp25 \
      libssl3 \
      libpq5 \
      libuuid1 \
      zlib1g \
      libc-ares2 \
      libbrotli1 \
      postgresql-client-14 \
      curl \
      ca-certificates \
 && rm -rf /var/lib/apt/lists/*

COPY --from=test /src/build/windmill_server   /usr/local/bin/windmill_server
COPY --from=test /src/build/windmill_mcp_http  /usr/local/bin/windmill_mcp_http
COPY --from=test /src/build/windmill_rotate_sync_epoch /usr/local/bin/windmill_rotate_sync_epoch
COPY --from=test /src/build/windmill_resum_sync_digests /usr/local/bin/windmill_resum_sync_digests
COPY --from=test /src/build/windmill_subtree_inventory /usr/local/bin/windmill_subtree_inventory
COPY --from=test /src/build/windmill_roadmap_adopt /usr/local/bin/windmill_roadmap_adopt
COPY --from=test /src/db/schema.sql            /app/db/schema.sql
COPY --from=test /src/build/sync-compatibility.json /app/sync-compatibility.json

WORKDIR /app
EXPOSE 8080 8090

# Drop root: the binaries and schema are world-readable/executable, curl (healthcheck)
# needs no privilege, and psql runs in the separate migrate service — nothing here does.
RUN useradd --system --uid 10001 --user-group windmill

# The server writes temp upload shards under ./uploads (CWD is /app). /app is root-owned by
# WORKDIR, so without an owned uploads dir the non-root runtime user hits EACCES on every
# upload/OG-image/share-video temp write. Give it one it can write.
RUN mkdir -p /app/uploads && chown -R windmill:windmill /app/uploads
USER windmill

# The web server; a standalone MCP run names windmill_mcp_http as its command instead.
CMD ["windmill_server"]

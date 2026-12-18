#!/usr/bin/env bash
# Fails, naming each offending crate or edge, unless the crates keep the dependency rule in ARCHITECTURE.md.
set -euo pipefail

# The crates of the design's table, one per line.
CRATES='sync_core
sync_server
sync_postgres
sync_memory
sync_probe
sync_conformance
sync_http'

# Every edge allowed between them, counting normal and build dependencies.
ALLOWED_EDGES='sync_server -> sync_core
sync_postgres -> sync_server
sync_postgres -> sync_core
sync_memory -> sync_server
sync_memory -> sync_core
sync_probe -> sync_server
sync_probe -> sync_memory
sync_probe -> sync_postgres
sync_probe -> sync_core
sync_conformance -> sync_core
sync_conformance -> sync_server
sync_conformance -> sync_memory
sync_conformance -> sync_postgres
sync_conformance -> sync_probe
sync_http -> sync_server
sync_http -> sync_core'

# Crates outside the workspace each crate but sync_core may depend on, one `crate -> dependency`
# per line. The design allows sync_server tokio and tracing, sync_http what serves HTTP/1.1 and its
# WebSocket on tokio, and the test-only sync_conformance what its relay between a store and its PostgreSQL
# server needs.
OUTSIDE_ALLOWED_EDGES='sync_postgres -> sqlx
sync_postgres -> tokio
sync_probe -> sqlx
sync_server -> tokio
sync_server -> tracing
sync_conformance -> sqlx
sync_conformance -> tokio
sync_http -> axum
sync_http -> bytes
sync_http -> form_urlencoded
sync_http -> futures-util
sync_http -> http-body
sync_http -> http-body-util
sync_http -> hyper
sync_http -> hyper-util
sync_http -> tokio
sync_http -> tokio-tungstenite
sync_http -> tokio-util
sync_http -> tracing'

# Crates sync_core may depend on outside its tests, one per line. Each addition is a reviewed decision.
CORE_ALLOWED_CRATES='ryu-js
sha2
base64'

# Each product crate's source, one per line. A product keeps to its own tables through the storage its store lends
# it (sync-server.md §5.3): its SQL names no `sync.*` table, and it imports none of the modules in which sync_postgres
# keeps the engine's tables and claims. Its migrations, which run on the pool before a service serves, are not read.
PRODUCT_SOURCES='crates/probe/src'

ENGINE_MODULES='accounts|claims|erased_accounts|meta|replicas|requests|results|revisions|rows|scopes'

# Run from the workspace so rustup picks the pinned toolchain and cargo finds the manifest.
cd "$(dirname "${BASH_SOURCE[0]}")"
metadata="$(cargo metadata --format-version 1 --no-deps)"

if ! jq -e 'any(.packages[]; .name == "sync_core")' <<<"$metadata" >/dev/null; then
  echo "check-dependencies.sh: the workspace has no crate named sync_core, so the rule checks nothing" >&2
  exit 1
fi

workspace_crates="$(jq -r '.packages[].name' <<<"$metadata" | sort)"

# dev-dependencies build tests only, never a service that links the library, so no rule counts them.
workspace_edges="$(jq -r '
  [.packages[].name] as $crates
  | [.packages[] | .name as $crate
     | .dependencies[] | select(.kind != "dev" and (.name | IN($crates[])))
     | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

core_dependencies="$(jq -r '
  [.packages[] | select(.name == "sync_core")
   | .dependencies[] | select(.kind != "dev") | .name]
  | unique[]' <<<"$metadata")"

outside_edges="$(jq -r '
  [.packages[].name] as $crates
  | [.packages[] | select(.name != "sync_core") | .name as $crate
     | .dependencies[] | select(.kind != "dev" and (.name | IN($crates[]) | not))
     | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

broken=0

while IFS= read -r crate; do
  if ! grep -qxF "$crate" <<<"$CRATES"; then
    echo "check-dependencies.sh: $crate is not a crate of the design's table" >&2
    broken=1
  fi
done <<<"$workspace_crates"

while IFS= read -r edge; do
  [[ -n "$edge" ]] || continue
  if ! grep -qxF "$edge" <<<"$ALLOWED_EDGES"; then
    echo "check-dependencies.sh: $edge is not an allowed edge between the library's crates" >&2
    broken=1
  fi
done <<<"$workspace_edges"

while IFS= read -r dependency; do
  [[ -n "$dependency" ]] || continue
  if ! grep -qxF "$dependency" <<<"$CORE_ALLOWED_CRATES"; then
    echo "check-dependencies.sh: sync_core -> $dependency, but sync_core depends only on the crates in CORE_ALLOWED_CRATES" >&2
    broken=1
  fi
done <<<"$core_dependencies"

while IFS= read -r edge; do
  [[ -n "$edge" ]] || continue
  if ! grep -qxF "$edge" <<<"$OUTSIDE_ALLOWED_EDGES"; then
    echo "check-dependencies.sh: $edge, but a crate past sync_core depends outside the workspace only through OUTSIDE_ALLOWED_EDGES" >&2
    broken=1
  fi
done <<<"$outside_edges"

while IFS= read -r source; do
  if [[ ! -d "$source" ]]; then
    echo "check-dependencies.sh: $source is in PRODUCT_SOURCES but is no directory, so nothing of it is read" >&2
    broken=1
    continue
  fi

  while IFS=: read -r file line table; do
    [[ -n "$file" ]] || continue
    echo "check-dependencies.sh: $file:$line names $table, but a product's SQL names only its own tables" >&2
    broken=1
  done <<<"$(grep -rnoE '\bsync\.[a-z_]+' "$source" || true)"

  while IFS=: read -r file line path; do
    [[ -n "$file" ]] || continue
    echo "check-dependencies.sh: $file:$line imports sync_postgres::${path##*[^a-z_]}, but a product reaches no engine module of sync_postgres" >&2
    broken=1
  done <<<"$(grep -rnoE "sync_postgres::(\{[^}]*)?\b($ENGINE_MODULES)\b" "$source" || true)"
done <<<"$PRODUCT_SOURCES"

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the dependency rule holds"

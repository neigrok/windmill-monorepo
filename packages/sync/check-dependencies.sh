#!/usr/bin/env bash
# Fails, naming each offending crate or edge, unless the crates keep the dependency rule in ARCHITECTURE.md.
set -euo pipefail

# The crates of the design's table that exist, one per line.
BUILT_CRATES='sync_core
sync_server
sync_postgres
sync_memory
sync_probe
sync_conformance'

# The crates of the design's table still to come. One that lands moves to BUILT_CRATES with its edges.
CRATES_TO_COME='sync_http'

# Every edge allowed between the built crates, counting normal and build dependencies.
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
sync_conformance -> sync_probe'

# Crates outside the workspace each built crate but sync_core may depend on, one `crate -> dependency`
# per line. The design allows sync_server tokio and tracing, and the test-only sync_conformance what its
# relay between a store and its PostgreSQL server needs.
OUTSIDE_ALLOWED_EDGES='sync_postgres -> sqlx
sync_probe -> sqlx
sync_server -> tokio
sync_server -> tracing
sync_conformance -> sqlx
sync_conformance -> tokio'

# Crates sync_core may depend on outside its tests, one per line. Each addition is a reviewed decision.
CORE_ALLOWED_CRATES='ryu-js
sha2
base64'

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
  if grep -qxF "$crate" <<<"$BUILT_CRATES"; then
    continue
  fi
  if grep -qxF "$crate" <<<"$CRATES_TO_COME"; then
    echo "check-dependencies.sh: $crate has landed: move it from CRATES_TO_COME to BUILT_CRATES and allow its edges" >&2
  else
    echo "check-dependencies.sh: $crate is not a crate of the design's table" >&2
  fi
  broken=1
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

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the dependency rule holds"

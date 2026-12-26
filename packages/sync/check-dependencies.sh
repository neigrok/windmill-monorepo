#!/usr/bin/env bash
# Fails, naming each offending crate, edge, comment or lock file, unless the crates keep the dependency rule in
# ARCHITECTURE.md and every workspace that stands on this one still locks it as it is.
set -euo pipefail

# The crates of the designs' tables, the server's and the client's, one per line.
CRATES='sync_core
sync_replica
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
sync_conformance -> sync_replica
sync_replica -> sync_core
sync_http -> sync_server
sync_http -> sync_core'

# Crates outside the workspace each crate but sync_core may depend on, one `crate -> dependency`
# per line. The design allows sync_postgres the stream a statement answers in (futures-util), sync_server
# tokio and tracing, sync_http what serves HTTP/1.1 and its WebSocket on tokio, and the test-only
# sync_conformance what its relay between a store and its PostgreSQL server and its scratch databases need.
OUTSIDE_ALLOWED_EDGES='sync_postgres -> sqlx
sync_postgres -> futures-util
sync_postgres -> tokio
sync_probe -> sqlx
sync_server -> tokio
sync_server -> tracing
sync_conformance -> futures-util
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

# Each product crate's source in this workspace, one per line, read by check-product-source.pl; a
# product crate outside it runs that file from its own service's script. Its migrations, which run on the pool before
# a service serves, are not read.
PRODUCT_SOURCES='crates/probe/src'

# Inside sync_replica each folder of the calls names only itself and the modules under it, one `folder -> module`
# per line: what an instance holds reads no store, nothing of a store or a model knows an instance, and a store
# knows no model. A file's unit tests, from its `#[cfg(test)]` on, may name what they need.
REPLICA_SOURCE='crates/replica/src'
REPLICA_MODULE_EDGES='instance -> model
queue -> model
queue -> store
queue -> errors
journal -> model
journal -> store
journal -> errors
views -> instance
views -> queue
views -> model
views -> store
views -> errors
heard -> instance
heard -> outcome
gestures -> views
gestures -> model
gestures -> errors
decisions -> given
decisions -> gestures
decisions -> queue
decisions -> journal
decisions -> clock
decisions -> identity
decisions -> instance
decisions -> views
decisions -> heard
decisions -> outcome
decisions -> model
decisions -> store
decisions -> errors
queries -> given
queries -> instance
queries -> views
queries -> queue
queries -> outcome
queries -> model
queries -> store
queries -> clock
queries -> errors
model -> store
model -> clock
model -> errors
store -> errors'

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
  perl check-product-source.pl "$source" || broken=1
done <<<"$PRODUCT_SOURCES"

while IFS= read -r folder; do
  if [[ ! -d "$REPLICA_SOURCE/$folder" ]]; then
    echo "check-dependencies.sh: $REPLICA_SOURCE has no folder $folder, so REPLICA_MODULE_EDGES checks nothing of it" >&2
    broken=1
    continue
  fi
  shipped="$(find "$REPLICA_SOURCE/$folder" -name '*.rs' -exec awk 'FNR == 1 { tests = 0 } /^#\[cfg\(test\)\]/ { tests = 1 } !tests' {} +)"
  named="$(grep -oE 'crate::[a-z_]+' <<<"$shipped" | sed 's/^crate:://' | sort -u || true)"
  while IFS= read -r module; do
    [[ -n "$module" && "$module" != "$folder" ]] || continue
    if ! grep -qxF "$folder -> $module" <<<"$REPLICA_MODULE_EDGES"; then
      echo "check-dependencies.sh: sync_replica's $folder names crate::$module, but a folder names only the modules REPLICA_MODULE_EDGES puts under it" >&2
      broken=1
    fi
  done <<<"$named"
done <<<"$(cut -d' ' -f1 <<<"$REPLICA_MODULE_EDGES" | sort -u)"

# Each comment in the crates is one line, none is a doc comment and none cites a section, as AGENTS.md has it.
rust_sources="$(find crates -name '*.rs' | sort)"
if [[ -z "$rust_sources" ]]; then
  echo "check-dependencies.sh: crates holds no .rs file, so no comment is checked" >&2
  exit 1
fi
xargs awk -v place='the library' -f check-comments.awk <<<"$rust_sources" >&2 || broken=1

# A workspace that stands on this one locks its crates, so a crate or an edge added here leaves its lock file behind,
# and every cargo command its own checks run with --locked then fails. Cargo says whether each still holds: offline,
# unless the caller lets it fetch what a machine lacks with CARGO_NET_OFFLINE=false, as the workflow does.
repository="$(cd ../.. && pwd)"
dependents=0
for lock in ../*/Cargo.lock ../../services/*/Cargo.lock; do
  [[ -e "$lock" && ! "$lock" -ef Cargo.lock ]] || continue
  grep -qx 'name = "sync_core"' "$lock" || continue
  dependents=$((dependents + 1))

  workspace="$(cd "$(dirname "$lock")" && pwd)"
  place="${workspace#"$repository"/}"
  if ! refusal="$(cd "$workspace" && CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}" cargo metadata --locked --format-version 1 2>&1 >/dev/null)"; then
    echo "$refusal" >&2
    echo "check-dependencies.sh: cargo does not take $place/Cargo.lock as it stands, and says why above. A lock file to update is renewed by \`cargo metadata --offline\` in $place and goes with the change that left it behind; a crate this machine lacks is fetched by running this script with CARGO_NET_OFFLINE=false" >&2
    broken=1
  fi
done

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the dependency rule and the one-line comments hold, and $dependents workspaces that stand on this one lock it as it is"

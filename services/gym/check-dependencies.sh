#!/usr/bin/env bash
# Fails, naming each offending edge or comment, unless the crates keep the dependency rule in ARCHITECTURE.md.
set -euo pipefail

# The shared packages' crates, the sync-server library's and what every product's service shares, governed beside the
# service's own: an edge to one the table below does not name fails, test-only ones included.
SHARED_CRATES='service_mcp
service_process
service_shell
service_web
sync_core
sync_server
sync_postgres
sync_http
sync_memory
sync_probe
sync_conformance'

# Every edge allowed between the governed crates, normal and build dependencies alike: the crate table
# of gym-service.md. Crates still to come are named, so each later landing only adds its crate.
ALLOWED_EDGES='binding -> domain
binding -> sync_core
binding -> sync_server
storage -> domain
storage -> binding
storage -> sync_core
storage -> sync_server
storage -> sync_postgres
actions -> domain
actions -> binding
actions -> sync_server
mcp -> domain
mcp -> actions
mcp -> service_mcp
rest -> domain
server -> domain
server -> binding
server -> storage
server -> actions
server -> mcp
server -> rest
server -> service_process
server -> service_shell
server -> service_web
server -> sync_core
server -> sync_server
server -> sync_postgres
server -> sync_http
copy -> domain
copy -> binding
copy -> storage
copy -> sync_core
copy -> sync_server
copy -> sync_postgres'

# Crates domain may depend on outside its tests, one per line. Each addition is a reviewed decision.
DOMAIN_ALLOWED_CRATES='unicode-normalization'

# The source of each crate whose code runs on the storage the engine lends the product, one per line, read by the
# library's own product rules: no `sync.*` table, no advisory lock, no engine module of
# sync_postgres. A crate that comes to hold the product's SQL joins it.
PRODUCT_SOURCES='crates/binding/src
crates/storage/src'
PRODUCT_RULES='../../packages/sync/check-product-source.pl'

# The library's one-line comment rule, which the service's sources keep as the library's do.
COMMENT_RULES='../../packages/sync/check-comments.awk'

# Run from the workspace so rustup picks the pinned toolchain and cargo finds the manifest.
cd "$(dirname "${BASH_SOURCE[0]}")"
metadata="$(cargo metadata --format-version 1 --no-deps)"

if ! jq -e 'any(.packages[]; .name == "domain")' <<<"$metadata" >/dev/null; then
  echo "check-dependencies.sh: the workspace has no crate named domain, so the rule checks nothing" >&2
  exit 1
fi

# dev-dependencies build tests only, never the service, so neither rule counts them.
governed_edges="$(jq -r --arg shared "$SHARED_CRATES" '
  ([.packages[].name] + ($shared | split("\n"))) as $governed
  | [.packages[] | .name as $crate
     | .dependencies[] | select(.kind != "dev" and (.name | IN($governed[])))
     | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

domain_dependencies="$(jq -r '
  [.packages[] | select(.name == "domain")
   | .dependencies[] | select(.kind != "dev") | .name]
  | unique[]' <<<"$metadata")"

broken=0

while IFS= read -r edge; do
  [[ -n "$edge" ]] || continue
  if ! grep -qxF "$edge" <<<"$ALLOWED_EDGES"; then
    echo "check-dependencies.sh: $edge is not an allowed edge between the governed crates" >&2
    broken=1
  fi
done <<<"$governed_edges"

while IFS= read -r dependency; do
  [[ -n "$dependency" ]] || continue
  if ! grep -qxF "$dependency" <<<"$DOMAIN_ALLOWED_CRATES"; then
    echo "check-dependencies.sh: domain -> $dependency, but domain depends only on the crates in DOMAIN_ALLOWED_CRATES" >&2
    broken=1
  fi
done <<<"$domain_dependencies"

while IFS= read -r source; do
  [[ -n "$source" ]] || continue
  perl "$PRODUCT_RULES" "$source" || broken=1
done <<<"$PRODUCT_SOURCES"

# Each comment in the crates and the tools is one line, none is a doc comment and none cites a section.
rust_sources="$(find crates tools -name '*.rs' | sort)"
if [[ -z "$rust_sources" ]]; then
  echo "check-dependencies.sh: the crates and the tools hold no .rs file, so no comment is checked" >&2
  exit 1
fi
xargs awk -v place='the service' -f "$COMMENT_RULES" <<<"$rust_sources" >&2 || broken=1

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the dependency rule and the one-line comments hold"

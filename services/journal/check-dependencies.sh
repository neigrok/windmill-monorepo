#!/usr/bin/env bash
# Fails, naming each offending edge or comment, unless the crates keep the dependency rule in ARCHITECTURE.md.
set -euo pipefail

# The shared packages' crates, every product's rules, what every product's service shares and the sync-server library's,
# governed beside the service's own: an edge to one the table below does not name fails, test-only ones included.
SHARED_CRATES='product_roadmap
product_gym
product_journal
product_vectors
service_mcp
service_process
service_shell
sync_core
sync_server
sync_postgres
sync_http
sync_memory
sync_probe
sync_conformance'

# Every edge allowed between the governed crates, normal and build dependencies alike: the crate table
# of journal-service.md. Crates still to come are named, so each later landing only adds its crate.
ALLOWED_EDGES='echoes -> product_journal
journal_binding -> product_journal
journal_binding -> echoes
journal_binding -> sync_core
journal_binding -> sync_server
storage -> product_journal
storage -> echoes
storage -> journal_binding
storage -> sync_server
storage -> sync_postgres
models -> echoes
actions -> product_journal
actions -> echoes
actions -> journal_binding
actions -> sync_server
server -> product_journal
server -> echoes
server -> journal_binding
server -> storage
server -> models
server -> actions
server -> service_process
server -> service_shell
server -> sync_core
server -> sync_server
server -> sync_postgres
server -> sync_http
copy -> product_journal
copy -> echoes
copy -> journal_binding
copy -> storage
copy -> sync_core
copy -> sync_server
copy -> sync_postgres'

# Crates from outside the table that echoes, the service's own rules, may depend on outside its tests, one per line. Each
# addition is a reviewed decision.
ECHOES_ALLOWED_CRATES='sha2'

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

if ! jq -e 'any(.packages[]; .name == "echoes")' <<<"$metadata" >/dev/null; then
  echo "check-dependencies.sh: the workspace has no crate named echoes, so the rules check nothing" >&2
  exit 1
fi

# dev-dependencies build tests only, never the service, so neither rule counts them.
# The products' shared cases are the exception: no service takes them, in its tests either.
governed_edges="$(jq -r --arg shared "$SHARED_CRATES" '
  ([.packages[].name] + ($shared | split("\n"))) as $governed
  | [.packages[] | .name as $crate
     | .dependencies[] | select((.kind != "dev" or .name == "product_vectors") and (.name | IN($governed[])))
     | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

# An edge between two governed crates is the table's to judge, not this list's.
echoes_dependencies="$(jq -r --arg shared "$SHARED_CRATES" '
  ([.packages[].name] + ($shared | split("\n"))) as $governed
  | [.packages[] | select(.name == "echoes")
     | .dependencies[] | select(.kind != "dev" and (.name | IN($governed[]) | not)) | .name]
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
  if ! grep -qxF "$dependency" <<<"$ECHOES_ALLOWED_CRATES"; then
    echo "check-dependencies.sh: echoes -> $dependency, but beside the table echoes depends only on the crates in ECHOES_ALLOWED_CRATES" >&2
    broken=1
  fi
done <<<"$echoes_dependencies"

while IFS= read -r source; do
  [[ -n "$source" ]] || continue
  perl "$PRODUCT_RULES" "$source" || broken=1
done <<<"$PRODUCT_SOURCES"

# Each comment in the crates, the tests and the tools is one line, none is a doc comment and none cites a section.
rust_sources="$(find crates tests tools -name '*.rs' | sort)"
if [[ -z "$rust_sources" ]]; then
  echo "check-dependencies.sh: the crates, the tests and the tools hold no .rs file, so no comment is checked" >&2
  exit 1
fi
xargs awk -v place='the service' -f "$COMMENT_RULES" <<<"$rust_sources" >&2 || broken=1

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the dependency rule and the one-line comments hold"

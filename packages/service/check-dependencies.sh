#!/usr/bin/env bash
# Fails, naming each offending edge, product or comment, unless the crates keep the rules in ARCHITECTURE.md.
set -euo pipefail

# The sync-server library's crates, governed beside the package's own: an edge to one the
# table below does not name fails, test-only ones included.
SHARED_CRATES='sync_core
sync_server
sync_postgres
sync_http
sync_memory
sync_probe
sync_conformance'

# Every edge allowed between the governed crates, normal and build dependencies alike.
ALLOWED_EDGES='service_mcp -> sync_core
service_shell -> service_mcp
service_shell -> sync_core
service_shell -> sync_server
service_shell -> sync_postgres
service_shell -> sync_http'

# Crates outside both packages that service_mcp, the protocol alone, may depend on. Each addition is a reviewed decision.
MCP_ALLOWED_CRATES='getrandom
serde
serde_json
tracing'

# The products served over the package, none of which its sources name.
PRODUCTS='roadmap|gym|journal'

# The library's one-line comment rule, which the package's sources keep as the library's do.
COMMENT_RULES='../sync/check-comments.awk'

# Run from the workspace so rustup picks the pinned toolchain and cargo finds the manifest.
cd "$(dirname "${BASH_SOURCE[0]}")"
metadata="$(cargo metadata --format-version 1 --no-deps)"

if ! jq -e 'any(.packages[]; .name == "service_mcp")' <<<"$metadata" >/dev/null; then
  echo "check-dependencies.sh: the workspace has no crate named service_mcp, so the rule checks nothing" >&2
  exit 1
fi

# dev-dependencies build tests only, never a service that links the package, so no rule counts them.
governed_edges="$(jq -r --arg shared "$SHARED_CRATES" '
  ([.packages[].name] + ($shared | split("\n"))) as $governed
  | [.packages[] | .name as $crate
     | .dependencies[] | select(.kind != "dev" and (.name | IN($governed[])))
     | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

mcp_dependencies="$(jq -r --arg shared "$SHARED_CRATES" '
  ($shared | split("\n")) as $shared
  | [.packages[] | select(.name == "service_mcp")
     | .dependencies[] | select(.kind != "dev" and (.name | IN($shared[]) | not)) | .name]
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
  if ! grep -qxF "$dependency" <<<"$MCP_ALLOWED_CRATES"; then
    echo "check-dependencies.sh: service_mcp -> $dependency, but service_mcp depends only on the crates in MCP_ALLOWED_CRATES" >&2
    broken=1
  fi
done <<<"$mcp_dependencies"

rust_sources="$(find crates -name '*.rs' | sort)"
if [[ -z "$rust_sources" ]]; then
  echo "check-dependencies.sh: crates holds no .rs file, so no source is checked" >&2
  exit 1
fi

if xargs grep -niE "$PRODUCTS" <<<"$rust_sources" >&2; then
  echo "check-dependencies.sh: the lines above name a product, but the package serves every one alike" >&2
  broken=1
fi

# Each comment in the crates is one line, none is a doc comment and none cites a section.
xargs awk -v place='the package' -f "$COMMENT_RULES" <<<"$rust_sources" >&2 || broken=1

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the dependency rule, the products' absence and the one-line comments hold"

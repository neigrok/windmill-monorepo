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
service_process -> sync_core
service_process -> sync_server
service_shell -> service_mcp
service_shell -> service_process
service_shell -> service_web
service_shell -> sync_core
service_shell -> sync_server
service_shell -> sync_postgres
service_shell -> sync_http
service_web -> service_process
service_web -> sync_http'

# Crates outside both packages that service_mcp, the protocol alone, service_process, what any process of ours has around
# it, and service_web, what stands before any service's routes, may depend on. Each addition is a reviewed decision. service_shell, which joins them all, has no such list.
OUTSIDE_ALLOWED_EDGES='service_mcp -> serde
service_mcp -> serde_json
service_mcp -> tracing
service_process -> axum
service_process -> reqwest
service_process -> sentry
service_process -> tokio
service_process -> tracing
service_process -> tracing-subscriber
service_process -> url
service_web -> axum
service_web -> serde
service_web -> serde_json
service_web -> sha2
service_web -> subtle
service_web -> tracing'

# The products served over the package, none of which its sources name.
PRODUCTS='roadmap|gym|journal'

# The library's one-line comment rule, which the package's sources keep as the library's do.
COMMENT_RULES='../sync/check-comments.awk'

# Run from the workspace so rustup picks the pinned toolchain and cargo finds the manifest.
cd "$(dirname "${BASH_SOURCE[0]}")"
metadata="$(cargo metadata --format-version 1 --no-deps)"

if ! jq -e '[.packages[].name] | contains(["service_mcp", "service_process", "service_web"])' <<<"$metadata" >/dev/null; then
  echo "check-dependencies.sh: the workspace lacks service_mcp, service_process or service_web, so its rule checks nothing" >&2
  exit 1
fi

# dev-dependencies build tests only, never a service that links the package, so no rule counts them.
governed_edges="$(jq -r --arg shared "$SHARED_CRATES" '
  ([.packages[].name] + ($shared | split("\n"))) as $governed
  | [.packages[] | .name as $crate
     | .dependencies[] | select(.kind != "dev" and (.name | IN($governed[])))
     | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

outside_edges="$(jq -r --arg shared "$SHARED_CRATES" '
  ([.packages[].name] + ($shared | split("\n"))) as $governed
  | [.packages[] | select(.name != "service_shell") | .name as $crate
     | .dependencies[] | select(.kind != "dev" and (.name | IN($governed[]) | not))
     | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

broken=0

while IFS= read -r edge; do
  [[ -n "$edge" ]] || continue
  if ! grep -qxF "$edge" <<<"$ALLOWED_EDGES"; then
    echo "check-dependencies.sh: $edge is not an allowed edge between the governed crates" >&2
    broken=1
  fi
done <<<"$governed_edges"

while IFS= read -r edge; do
  [[ -n "$edge" ]] || continue
  if ! grep -qxF "$edge" <<<"$OUTSIDE_ALLOWED_EDGES"; then
    echo "check-dependencies.sh: $edge is not in OUTSIDE_ALLOWED_EDGES, the crates from outside a crate here may take" >&2
    broken=1
  fi
done <<<"$outside_edges"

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

#!/usr/bin/env bash
# Fails, naming each offending edge or comment, unless the crates keep the dependency rule in ARCHITECTURE.md.
set -euo pipefail

# The shared packages' crates the service builds against, governed beside its own: an edge to one the table below does not
# name fails.
SHARED_CRATES='service_mcp
service_process
service_shell
service_web
sync_core
sync_server
sync_postgres
sync_http'

# Every edge allowed between the governed crates, normal and build dependencies alike.
ALLOWED_EDGES='storage -> domain
vendors -> domain
actions -> domain
actions -> storage
server -> domain
server -> storage
server -> vendors
server -> actions
server -> service_process
server -> service_web
server -> sync_http
server -> sync_server'

# The crates from outside the table the domain may depend on outside its tests, one per line. Each addition is a reviewed
# decision.
DOMAIN_CRATES='domain'
DOMAIN_ALLOWED_CRATES='base64
sha2
uuid'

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

# An edge between two crates of the workspace, or to the library, is the table's to judge, not this list's.
domain_dependencies="$(jq -r --arg shared "$SHARED_CRATES" --arg domain "$DOMAIN_CRATES" '
  ([.packages[].name] + ($shared | split("\n"))) as $governed
  | ($domain | split("\n")) as $domain_crates
  | [.packages[] | select(.name | IN($domain_crates[])) | .name as $crate
     | .dependencies[] | select(.kind != "dev" and (.name | IN($governed[]) | not))
     | "\($crate) \(.name)"]
  | unique[]' <<<"$metadata")"

broken=0

while IFS= read -r edge; do
  [[ -n "$edge" ]] || continue
  if ! grep -qxF "$edge" <<<"$ALLOWED_EDGES"; then
    echo "check-dependencies.sh: $edge is not an allowed edge between the governed crates" >&2
    broken=1
  fi
done <<<"$governed_edges"

while read -r crate dependency; do
  [[ -n "$dependency" ]] || continue
  if ! grep -qxF "$dependency" <<<"$DOMAIN_ALLOWED_CRATES"; then
    echo "check-dependencies.sh: $crate -> $dependency, but beside the table the domain depends only on the crates in DOMAIN_ALLOWED_CRATES" >&2
    broken=1
  fi
done <<<"$domain_dependencies"

# Each comment in the crates is one line, none is a doc comment and none cites a section.
rust_sources="$(find crates -name '*.rs' | sort)"
if [[ -z "$rust_sources" ]]; then
  echo "check-dependencies.sh: the crates hold no .rs file, so no comment is checked" >&2
  exit 1
fi
xargs awk -v place='the service' -f "$COMMENT_RULES" <<<"$rust_sources" >&2 || broken=1

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the dependency rule and the one-line comments hold"

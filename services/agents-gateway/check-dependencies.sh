#!/usr/bin/env bash
# Fails, naming each offending dependency or comment, unless the gateway keeps the rules in ARCHITECTURE.md.
set -euo pipefail

# What the gateway may depend on outside its tests, one per line. Each addition is a reviewed decision: it takes the
# protocol, what any process of ours has around it and the library's listener, and never service_shell, a store or a
# product's crate.
ALLOWED_DEPENDENCIES='axum
futures-util
http-body-util
hyper
hyper-util
serde
serde_json
service_mcp
service_process
sync_core
sync_http
sync_server
tokio
tokio-util
tracing'

# The products served behind it, which its settings name and its sources never do.
PRODUCTS='roadmap|gym|journal'

# The library's one-line comment rule, which the gateway's sources keep as the library's do.
COMMENT_RULES='../../packages/sync/check-comments.awk'

# Run from the package so rustup picks the pinned toolchain and cargo finds the manifest.
cd "$(dirname "${BASH_SOURCE[0]}")"
metadata="$(cargo metadata --format-version 1 --no-deps)"

if ! jq -e 'any(.packages[]; .name == "agents_gateway")' <<<"$metadata" >/dev/null; then
  echo "check-dependencies.sh: there is no crate named agents_gateway, so the rule checks nothing" >&2
  exit 1
fi

# dev-dependencies build tests only, never the service, so the rule does not count them.
dependencies="$(jq -r '[.packages[].dependencies[] | select(.kind != "dev") | .name] | unique[]' <<<"$metadata")"

broken=0

while IFS= read -r dependency; do
  [[ -n "$dependency" ]] || continue
  if ! grep -qxF "$dependency" <<<"$ALLOWED_DEPENDENCIES"; then
    echo "check-dependencies.sh: the gateway depends on $dependency, which is not in ALLOWED_DEPENDENCIES" >&2
    broken=1
  fi
done <<<"$dependencies"

rust_sources="$(find src tests -name '*.rs' | sort)"
if [[ -z "$rust_sources" ]]; then
  echo "check-dependencies.sh: src and tests hold no .rs file, so no source is checked" >&2
  exit 1
fi

if xargs grep -niE "$PRODUCTS" <<<"$rust_sources" >&2; then
  echo "check-dependencies.sh: the lines above name a product, but AGENTS_GATEWAY_SERVICES alone does" >&2
  broken=1
fi

# Each comment is one line, none is a doc comment and none cites a section.
xargs awk -v place='the gateway' -f "$COMMENT_RULES" <<<"$rust_sources" >&2 || broken=1

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the dependencies, the products' absence and the one-line comments hold"

#!/usr/bin/env bash
# Fails, naming each offending crate, edge, line or comment, unless the crates keep the rules in ARCHITECTURE.md.
set -euo pipefail

# The products' crates, one per line. None depends on another.
PRODUCTS='product_roadmap
product_gym
product_journal'

# The one sort of them all, which any product may stand on, and which stands on nothing.
ORDER='order'

# The other crate here that is no product: it puts the contract's shared cases to the products, so it alone may depend on
# any of them, and nothing here may depend on it.
VECTORS='product_vectors'

# The crates from outside each may depend on outside its tests, one `crate -> dependency` per line. Each addition is a
# reviewed decision: a product's are built into the services and into the phone's app alike.
ALLOWED_EDGES='product_roadmap -> sha2
product_gym -> unicode-normalization
product_vectors -> serde
product_vectors -> serde_json'

# What reads a clock, a zone, a file, a socket or the environment, or starts a thread or a process: a product's rules are
# given what they need as a value.
OUTSIDE_WORLD='std::(env|fs|io|net|process|thread)|(SystemTime|Instant)::now'

# The library's one-line comment rule, which these sources keep as the library's do.
COMMENT_RULES='../sync/check-comments.awk'

# Run from the workspace so rustup picks the pinned toolchain and cargo finds the manifest.
cd "$(dirname "${BASH_SOURCE[0]}")"
metadata="$(cargo metadata --format-version 1 --no-deps)"

workspace_crates="$(jq -r '.packages[].name' <<<"$metadata" | sort)"
if [[ "$workspace_crates" != "$(sort <<<"$PRODUCTS"$'\n'"$ORDER"$'\n'"$VECTORS")" ]]; then
  echo "check-dependencies.sh: the workspace's crates are not PRODUCTS, one for each product, $ORDER and $VECTORS: ${workspace_crates//$'\n'/, }" >&2
  exit 1
fi

# dev-dependencies build tests only, never a service or an app, so the first rule does not count them.
edges="$(jq -r '
  [.packages[] | .name as $crate
   | .dependencies[] | select(.kind != "dev" and .path == null)
   | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

# A path leads to another crate of ours: a product, a service, the engine or a phone. No product knows one, in tests
# either: a product that tested itself through the vectors' crate would stand there twice, as two types that differ.
paths="$(jq -r '
  [.packages[] | .name as $crate
   | .dependencies[] | select(.path != null)
   | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

broken=0

while IFS= read -r edge; do
  [[ -n "$edge" ]] || continue
  if ! grep -qxF "$edge" <<<"$ALLOWED_EDGES"; then
    echo "check-dependencies.sh: $edge is not in ALLOWED_EDGES, the crates from outside a product may take" >&2
    broken=1
  fi
done <<<"$edges"

while IFS= read -r edge; do
  [[ -n "$edge" ]] || continue
  if [[ "${edge%% -> *}" == "$VECTORS" ]] && grep -qxF "${edge##* -> }" <<<"$PRODUCTS"; then
    continue
  fi
  if [[ "${edge##* -> }" == "$ORDER" ]] && grep -qxF "${edge%% -> *}" <<<"$PRODUCTS"; then
    continue
  fi
  echo "check-dependencies.sh: $edge is another crate of this repository: $VECTORS may depend on a product, and a product on $ORDER alone, its tests included" >&2
  broken=1
done <<<"$paths"

rust_sources="$(find crates -name '*.rs' | sort)"
if [[ -z "$rust_sources" ]]; then
  echo "check-dependencies.sh: crates holds no .rs file, so no source is checked" >&2
  exit 1
fi

shipped_sources="$(grep '/src/' <<<"$rust_sources")"
if xargs grep -nE "$OUTSIDE_WORLD" <<<"$shipped_sources" >&2; then
  echo "check-dependencies.sh: the lines above reach outside, but a product's rules hold no I/O and read no clock" >&2
  broken=1
fi

# Each comment in the crates is one line, none is a doc comment and none cites a section.
xargs awk -v place='the package' -f "$COMMENT_RULES" <<<"$rust_sources" >&2 || broken=1

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the products stand apart, reach nothing outside, and the one-line comments hold"

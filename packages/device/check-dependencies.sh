#!/usr/bin/env bash
# Fails, naming each offending crate, edge, line or comment, unless the crates keep the rules in ARCHITECTURE.md.
set -euo pipefail

# Every edge a crate here may have outside its tests, one `crate -> dependency` per line, crates of this repository and
# from outside alike, those behind a feature included. Each addition is a reviewed decision: what stands here is built
# into the app on a person's phone.
ALLOWED_EDGES='device_account -> device_kit
device_account -> sync_core
device_account -> sync_replica
device_account -> sync_replica_sqlite
device_ai -> sync_core
device_android -> device_account
device_android -> device_ai
device_android -> device_app
device_android -> device_coach
device_android -> uniffi
device_android -> product_vectors
device_android -> device_graph
device_android -> device_gym
device_android -> device_journal
device_android -> device_kit
device_android -> device_roadmap
device_android -> product_gym
device_android -> product_journal
device_android -> product_roadmap
device_android -> sync_core
device_android -> sync_replica
device_app -> device_account
device_app -> device_ai
device_app -> device_coach
device_app -> device_graph
device_app -> device_gym
device_app -> device_journal
device_app -> device_kit
device_app -> device_roadmap
device_app -> product_gym
device_app -> product_journal
device_app -> product_roadmap
device_app -> sync_core
device_app -> sync_replica
device_app -> sync_replica_sqlite
device_coach -> device_ai
device_coach -> sync_core
device_kit -> base64
device_kit -> jiff
device_kit -> rustix
device_kit -> sync_core
device_kit -> sync_replica
device_kit -> sync_replica_sqlite
device_graph -> order
device_gym -> device_ai
device_gym -> device_coach
device_gym -> device_kit
device_gym -> order
device_gym -> product_gym
device_gym -> sync_core
device_gym -> sync_replica
device_gym -> sync_replica_sqlite
device_journal -> device_kit
device_journal -> order
device_journal -> product_journal
device_journal -> sync_core
device_journal -> sync_replica
device_journal -> sync_replica_sqlite
device_roadmap -> device_ai
device_roadmap -> device_coach
device_roadmap -> device_graph
device_roadmap -> device_kit
device_roadmap -> order
device_roadmap -> product_roadmap
device_roadmap -> sync_core
device_roadmap -> sync_replica
device_roadmap -> sync_replica_sqlite'

# The crate that alone names the binding's library and the products' shared cases.
BINDING='device_android'

# The crate for tests alone. No edge of the app may name it, and no crate beside it may name what a server is made of.
TESTING='device_testing'
SERVERS='["gym_binding", "journal_binding", "roadmap_binding", "sync_server", "sync_memory"]'

# The feature that alone brings the products' shared cases, and the crate it brings.
PROBE='probe'
VECTORS='product_vectors'

# The library's one-line comment rule, which these sources keep as the library's do.
COMMENT_RULES='../sync/check-comments.awk'

# Run from the workspace so rustup picks the pinned toolchain and cargo finds the manifest.
cd "$(dirname "${BASH_SOURCE[0]}")"
metadata="$(cargo metadata --format-version 1 --no-deps)"

if ! jq -e --arg binding "$BINDING" 'any(.packages[]; .name == $binding)' <<<"$metadata" >/dev/null; then
  echo "check-dependencies.sh: the workspace has no crate named $BINDING, so its rules check nothing" >&2
  exit 1
fi

broken=0

foreign_crates="$(jq -r '.packages[].name | select(startswith("device_") | not)' <<<"$metadata")"
if [[ -n "$foreign_crates" ]]; then
  echo "check-dependencies.sh: ${foreign_crates//$'\n'/, } is not named device_, as every crate here is" >&2
  broken=1
fi

# dev-dependencies build tests only, never the app, so this rule does not count them.
edges="$(jq -r --arg testing "$TESTING" '
  [.packages[] | .name as $crate | select($crate != $testing)
   | .dependencies[] | select(.kind != "dev")
   | "\($crate) -> \(.name)"]
  | unique[]' <<<"$metadata")"

while IFS= read -r edge; do
  [[ -n "$edge" ]] || continue
  if ! grep -qxF "$edge" <<<"$ALLOWED_EDGES"; then
    echo "check-dependencies.sh: $edge is not in ALLOWED_EDGES, all that the app is built from" >&2
    broken=1
  fi
done <<<"$edges"

server_edges="$(jq -r --arg testing "$TESTING" --argjson servers "$SERVERS" '
  .packages[] | .name as $crate | select($crate != $testing)
  | .dependencies[] | select(.name as $name | $servers | index($name))
  | "\($crate) -> \(.name)"' <<<"$metadata")"
if [[ -n "$server_edges" ]]; then
  echo "check-dependencies.sh: ${server_edges//$'\n'/, } brings a server here, and only $TESTING may, tests included" >&2
  broken=1
fi

# The shared cases are data the app never ships, so nothing may build them in but the probe, which nothing turns on. A
# crate's own tests may read them.
probe_leaks="$(jq -r --arg binding "$BINDING" --arg probe "$PROBE" --arg vectors "$VECTORS" '
  .packages[] | .name as $crate
  | (.dependencies[] | select(.name == $vectors and ($crate == $binding or .kind != "dev"))
     | if $crate != $binding then "\($crate) depends on \($vectors), and only \($binding) may"
       elif .kind != null or (.optional | not) then "\($crate) depends on \($vectors) outside the feature \($probe)"
       else empty end),
    (select($crate == $binding) | .features | to_entries[]
     | select(.key != $probe) | .key as $feature | .value[] | select(. == $probe or contains($vectors))
     | "the feature \($feature) turns on \(.), and only \($probe), asked for by name, may")' <<<"$metadata")"
if [[ -n "$probe_leaks" ]]; then
  while IFS= read -r leak; do
    echo "check-dependencies.sh: $leak" >&2
  done <<<"$probe_leaks"
  broken=1
fi

rust_sources="$(find crates -name '*.rs' | sort)"
if [[ -z "$rust_sources" ]]; then
  echo "check-dependencies.sh: crates holds no .rs file, so no source is checked" >&2
  exit 1
fi

# Each comment in the crates is one line, none is a doc comment and none cites a section.
xargs awk -v place='the package' -f "$COMMENT_RULES" <<<"$rust_sources" >&2 || broken=1

if (( broken )); then
  exit 1
fi
echo "check-dependencies.sh: the app is built from what ALLOWED_EDGES names, the probe is off, and the one-line comments hold"

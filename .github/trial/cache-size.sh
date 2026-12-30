#!/usr/bin/env bash
# What rust-cache would keep of Roadmap's check, with and without the libraries' debug information, and how long each takes.
set -euo pipefail
cd services/roadmap
cargo fetch --locked
for debug in 2 0; do
  export CARGO_PROFILE_DEV_DEBUG=$debug CARGO_PROFILE_TEST_DEBUG=$debug CARGO_INCREMENTAL=0
  rm -rf target
  began=$SECONDS
  cargo clippy --all-targets --locked -- -D warnings >/dev/null 2>&1
  cargo test --locked --no-run >/dev/null 2>&1
  took=$((SECONDS - began))
  mapfile -t members < <(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | "--package", .name')
  cargo clean "${members[@]}" >/dev/null 2>&1
  echo "debug=$debug: built in $took s; target $(du -sm target | cut -f1) MB, packed $(( $(tar -cf - target | zstd -3 -T0 | wc -c) / 1048576 )) MB"
done
echo "the registry: $(du -sm ~/.cargo/registry | cut -f1) MB, packed $(( $(tar -C ~ -cf - .cargo/registry/index .cargo/registry/cache | zstd -3 -T0 | wc -c) / 1048576 )) MB"

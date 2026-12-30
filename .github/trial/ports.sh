#!/usr/bin/env bash
# ports.sh <workspace> <cargo test arguments…> -- <test names…>: the tests as they were on main and as they are here, while
# somebody else takes every port that is given back.
set -euo pipefail
workspace=$1
shift
arguments=()
while [[ $1 != -- ]]; do arguments+=("$1"); shift; done
shift
here=$(git rev-parse HEAD)
sudo sysctl -q -w net.ipv4.ip_local_port_range="33000 33999"
for version in 7a3bfc4282 "$here"; do
  git checkout -q "$version" -- "$workspace"
  cd "$workspace"
  binary=$(cargo test --locked --no-run --message-format=json "${arguments[@]}" 2>build.log | jq -r 'select(.executable != null and .profile.test) | .executable' | tail -1) || { tail -40 build.log; exit 1; }
  cp "$binary" "/tmp/tests-$version"
  cd - >/dev/null
done
for version in 7a3bfc4282 "$here"; do
  for held in 0 700; do
    noise=()
    if (( held )); then for _ in 1 2; do python3 .github/trial/noise.py $((held / 2)) & noise+=($!); done; sleep 1; fi
    for name in "$@"; do
      echo "== $version, $held ports held by others: $name"
      (cd "$workspace" && "$GITHUB_WORKSPACE/.github/trial/repeat.sh" 60 2 "/tmp/tests-$version" --exact "$name" 2>&1 | head -60)
    done
    (( held == 0 )) || kill "${noise[@]}"
  done
done

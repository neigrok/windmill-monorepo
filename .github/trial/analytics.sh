#!/usr/bin/env bash
# The two tests of analytics as they were on main and as they are here, four at once on a machine that is busy besides.
set -euo pipefail
export ANALYTICS_TEST_DATABASE_URL=postgresql://postgres:ci@127.0.0.1:5432/postgres
here=$(git rev-parse HEAD)
declare -A name=([report]=a_zone_the_service_does_not_take [alerts]=a_chat_a_take_could_not_read)
for version in 7a3bfc4282 "$here"; do
  git checkout -q "$version" -- services/analytics
  for test in report alerts; do
    binary=$(cd services/analytics && cargo test --locked --no-run --message-format=json -p analytics-service --test $test 2>/dev/null | jq -r 'select(.executable != null and .profile.test) | .executable' | tail -1)
    cp "$binary" "/tmp/$test-$version"
  done
done
sudo apt-get install -y -q stress-ng >/dev/null 2>&1 || true
for version in 7a3bfc4282 "$here"; do
  for busy in 0 8; do
    if (( busy )); then stress-ng --cpu "$busy" --timeout 3000 >/dev/null 2>&1 & busy_id=$!; fi
    for test in report alerts; do
      echo "== $version, $busy others at work: $test"
      (cd services/analytics/crates/service && "$GITHUB_WORKSPACE/.github/trial/repeat.sh" 40 4 "/tmp/$test-$version" "${name[$test]}" 2>&1 | head -70)
    done
    if (( busy )); then kill "$busy_id"; fi
  done
done

#!/usr/bin/env bash
# Journal's test of the log as it was on main and as it is here.
set -euo pipefail
export JOURNAL_TEST_DATABASE_URL=postgresql://postgres:ci@127.0.0.1:5432/postgres
here=$(git rev-parse HEAD)
for version in 7a3bfc4282 "$here"; do
  git checkout -q "$version" -- services/journal
  binary=$(cd services/journal && cargo test --locked --no-run --message-format=json -p server --test api 2>/dev/null | jq -r 'select(.executable != null and .profile.test) | .executable' | tail -1)
  cp "$binary" "/tmp/api-$version"
done
sudo apt-get install -y -q stress-ng >/dev/null 2>&1 || true
names=$("/tmp/api-$here" --list 2>/dev/null | sed -n 's/^\(logs::.*\): test$/\1/p')
for version in 7a3bfc4282 "$here"; do
  for busy in 0 8; do
    if (( busy )); then stress-ng --cpu "$busy" --timeout 3000 >/dev/null 2>&1 & busy_id=$!; fi
    for name in $names; do
      echo "== $version, $busy others at work: $name"
      (cd services/journal && "$GITHUB_WORKSPACE/.github/trial/repeat.sh" 40 4 "/tmp/api-$version" --exact "$name" 2>&1 | head -40)
    done
    if (( busy )); then kill "$busy_id"; fi
  done
done

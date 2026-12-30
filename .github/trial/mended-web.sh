#!/usr/bin/env bash
# The mended browser tests as they were on main and as they are here, on a machine that is busy besides.
set -euo pipefail
sudo apt-get install -y -q stress-ng >/dev/null 2>&1 || true
stress-ng --cpu 6 --timeout 5000 >/dev/null 2>&1 &
busy=$!
here=$(git rev-parse HEAD)
for version in 7a3bfc4282 "$here"; do
  git checkout -q "$version" -- web/test
  cd web
  while read -r file name; do
    echo "== $version: $file, $name"
    ../.github/trial/repeat.sh 40 4 node --test --test-name-pattern="$name" "test/$file" 2>&1 | head -50
  done <<'TESTS'
products/roadmap/RoomMenu.test.js the popover reaches
products/roadmap/SkillTreeView.sync.browser.test.js publishes Saving, Saved and Offline to the real Shell at 744
products/gym/boot.browser.test.js .
products/roadmap/SkillTreeView.replica.browser.test.js .
telemetry/beacon.browser.test.js .
sw-browser.test.mjs .
TESTS
  cd ..
done
kill "$busy"

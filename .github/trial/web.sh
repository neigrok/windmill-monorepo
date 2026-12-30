#!/usr/bin/env bash
# web.sh <runs> <file under web/test> <part of the test's name>: that test over and over, four at once as in CI, and as many
# again on a machine that is busy besides.
set -euo pipefail
cd web
sudo apt-get install -y -q stress-ng >/dev/null 2>&1 || true
half=$(( $1 / 2 ))
echo "== nobody else at work"
../.github/trial/repeat.sh "$half" 4 node --test --test-name-pattern="$3" "test/$2"
stress-ng --cpu 6 --timeout 5000 >/dev/null 2>&1 &
busy=$!
echo "== six others at work"
../.github/trial/repeat.sh "$half" 4 node --test --test-name-pattern="$3" "test/$2"
kill "$busy"

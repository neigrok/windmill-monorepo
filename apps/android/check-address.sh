#!/usr/bin/env bash
# Holds built apps to the services each may speak to: check-address.sh <build>...
# The release speaks to the real ones, and no other build may name them. Fails, naming each build that is not so.
set -euo pipefail

(( $# > 0 )) || { echo "usage: check-address.sh <build>..." >&2; exit 1; }

REAL='https://windmill.works'
THIS_MACHINE='http://127.0.0.1:8972'

# An address with nothing after its host, as the services are named. A link to a page of the site is not one.
SERVICES='https?://(([a-z0-9-]+\.)*windmill\.works|127\.0\.0\.1)(:[0-9]+)?/?'

cd "$(dirname "${BASH_SOURCE[0]}")"
opened="$(mktemp -d)"
trap 'rm -rf "$opened"' EXIT

broken=0
fail() {
  echo "check-address.sh: $1" >&2
  broken=1
}

for build in "$@"; do
  apk="$(find "app/build/outputs/apk/$build" -name '*.apk')"
  [[ -f "$apk" ]] || { fail "the build named $build has left no app, or more than one"; continue; }

  wanted="$THIS_MACHINE"
  [[ "$build" != release ]] || wanted="$REAL"

  unzip -p "$apk" 'classes*.dex' >"$opened/code"
  held="$(strings -a "$opened/code" | grep -xE "$SERVICES" | sort -u || true)"
  if [[ "$held" != "$wanted" ]]; then
    fail "the build named $build speaks to [${held//$'\n'/, }], and it may speak to $wanted alone"
    continue
  fi
  echo "check-address.sh: the build named $build speaks to $wanted alone"
done

exit "$broken"

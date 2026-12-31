#!/usr/bin/env bash
# Holds built apps to the services each may speak to: check-address.sh <build>...
# The release speaks to the real ones, and no other build may name them in any form: the host is looked for wherever it
# stands in a text of the app, with a path behind it or another host before it. A sentence of the app's words may name the
# site to whoever reads it. Every other build speaks to the machine at the other end of the cable and tells it what fails, and
# the release may name that machine in no form either. Fails, naming each build that is not so.
set -euo pipefail

(( $# > 0 )) || { echo "usage: check-address.sh <build>..." >&2; exit 1; }

REAL='https://windmill.works'
THIS_MACHINE='http://127.0.0.1:8972'
REPORTS_HERE='http://probe@127.0.0.1:8971/1'

# Whether somebody can sign in. While nobody can, nothing is ever sent, and the shrinker takes the address out of the
# builds it makes small, with the code that would send. Since the session is there, every build must name its services.
HAS_SESSION=yes

# The builds the shrinker makes small. In any other the address must always be found, so the search is known to see it.
SHRUNK='release twin probe'

# The pages of the site that the app opens for a person, each written whole. Whatever else names the host is taken for a
# service's address.
PAGES='https://windmill.works/privacy.html#processors
https://windmill.works/terms.html'

# The site as a sentence names it: bare, with the next word or the sentence's end behind it. No address stands so.
IN_A_SENTENCE='(^| )windmill\.works( |\.( |$))'

# What a text of an app's code may hold between two of its own marks.
TEXT='[^[:cntrl:][:space:]"]*'

export LC_ALL=C

cd "$(dirname "${BASH_SOURCE[0]}")"
aapt2="${ANDROID_HOME:-$HOME/Library/Android/sdk}/build-tools/37.0.0/aapt2"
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

  rm -rf "$opened/app"
  unzip -qo "$apk" 'classes*.dex' -d "$opened/app"
  "$aapt2" dump strings "$apk" | sed -E -e 's/^String #[0-9]+ : //' -e "s/$IN_A_SENTENCE/\1\2/g" >"$opened/app/words"
  named="$(grep -haoiE "(([a-z]+:)?//)?([a-z0-9-]+\.)*windmill\.works$TEXT|https?://([a-z0-9]+@)?127\.0\.0\.1$TEXT" \
    "$opened"/app/* | sort -u || true)"
  spoken_to="$(grep -vxF -f <(printf '%s' "$PAGES") <<<"$named" || true)"

  wanted="$REAL"
  if [[ "$build" != release ]]; then
    wanted="$THIS_MACHINE"
    grep -qxF "$REPORTS_HERE" <<<"$spoken_to" || fail "the build named $build must tell what fails to $REPORTS_HERE, and does not name it"
    spoken_to="$(grep -vxF "$REPORTS_HERE" <<<"$spoken_to" || true)"
  fi

  if [[ -z "$spoken_to" && "$HAS_SESSION" == no && " $SHRUNK " == *" $build "* ]]; then
    echo "check-address.sh: the build named $build speaks to nobody, for nobody can sign in yet"
    continue
  fi
  strange="$(grep -vE "^${wanted//./\\.}(/|$)" <<<"$spoken_to" || true)"
  if [[ -z "$spoken_to" || -n "$strange" ]]; then
    fail "the build named $build must speak to $wanted alone, and names [${spoken_to//$'\n'/, }]"
    continue
  fi
  echo "check-address.sh: the build named $build speaks to $wanted alone"
done

exit "$broken"

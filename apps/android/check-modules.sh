#!/usr/bin/env bash
# Holds the app's modules to the one-way dependencies of android.md §3, by what their build files name.
# Fails, naming each module that reaches where it may not.
set -euo pipefail

# A module, then each of the others that it may name.
MAY_NAME='app coach core design gallery gym journal roadmap shell system
coach core design
core
design
eye
gallery design
gym coach core design
journal core design
pictures
roadmap coach core design
shell core design
system'

cd "$(dirname "${BASH_SOURCE[0]}")"
broken=0
fail() {
  echo "check-modules.sh: $1" >&2
  broken=1
}

built="$(sed -n 's/^include(\(.*\))$/\1/p' settings.gradle.kts | grep -oE '[a-z]+' | sort)"
known="$(cut -d' ' -f1 <<<"$MAY_NAME" | sort)"
[[ "$built" == "$known" ]] || fail "the build has the modules ${built//$'\n'/, }, and MAY_NAME knows ${known//$'\n'/, }"

while read -r module others; do
  while IFS= read -r named; do
    [[ -z "$named" || " $others " == *" $named "* ]] || fail "$module names $named, which android.md §3 does not let it"
  done < <(sed -n 's/.*project(":\([a-z]*\)").*/\1/p' "$module/build.gradle.kts")
done <<<"$MAY_NAME"

if (( broken )); then
  exit 1
fi
echo "check-modules.sh: every module names only those it may"

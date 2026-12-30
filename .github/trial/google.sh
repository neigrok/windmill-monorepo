#!/usr/bin/env bash
# The release as it is, and the one that names a made-up client of Google's: what each weighs, asks for and says of itself.
set -uo pipefail
git fetch -q origin android-app android/older-androids
git checkout -q --detach origin/android-app
git -c user.name=trial -c user.email=trial@example.com merge -q --no-edit origin/android/older-androids || exit 1
cd apps/android || exit 1
tools=$ANDROID_HOME/build-tools/37.0.0
mkdir -p /tmp/plain /tmp/google
look() {
  local apk
  apk=$(find app/build/outputs/apk/release -name '*.apk')
  stat -c '%s bytes: %n' "$apk"
  cp "$apk" "$1/app.apk"
  unzip -l "$apk" | awk '{print $1, $4}' | sort -k2 >"$1/files"
  "$tools/aapt2" dump permissions "$apk" >"$1/permissions"
  "$tools/aapt2" dump xmltree --file AndroidManifest.xml "$apk" | sed 's/ (line=[0-9]*)//; s/@0x[0-9a-f]*/@…/' >"$1/manifest"
  for processor in $(sed -n 's/^windmill\.abis=//p' gradle.properties | tr , ' '); do echo "$processor $(unzip -l "$apk" | awk -v p="lib/$processor/" 'index($4, p) {t += $1} END {print t}')"; done
  unzip -l "$apk" | awk '/\.dex$/ {t += $1} END {print "dex", t}'
}
echo "== the release as it is"
./gradlew -q :app:assembleRelease >/tmp/plain/log 2>&1; echo "assemble ended with $?"; tail -5 /tmp/plain/log
look /tmp/plain
name=000000000000-madeup.apps.googleusercontent.com
echo "== with a made-up client"
./gradlew -q :app:assembleRelease "-Pwindmill.googleClient=$name" >/tmp/google/log 2>&1; built=$?
echo "assemble ended with $built"; grep -vE '^\s*$|^\s+at ' /tmp/google/log | cut -c1-300 | head -80
if (( built )); then
  echo "== once more, with the sums written down"
  ./gradlew -q --write-verification-metadata sha256 :app:assembleRelease "-Pwindmill.googleClient=$name" >/tmp/google/log 2>&1; echo "ended with $?"
  git diff --stat -- gradle; git diff -- gradle/verification-metadata.xml | grep '^[+-]' | cut -c1-200 | head -120
fi
look /tmp/google
echo "== permissions"; diff /tmp/plain/permissions /tmp/google/permissions
echo "== manifest"; diff /tmp/plain/manifest /tmp/google/manifest | cut -c1-220
echo "== files that came, went or grew"; diff /tmp/plain/files /tmp/google/files | head -80
echo "== check-app.sh release"; ./check-app.sh release; echo "check-app.sh ended with $?"
echo "== lint over the release, with the client"; ./gradlew -q :app:lintRelease "-Pwindmill.googleClient=$name" 2>&1 | grep -vE '^\s*$|^\s+at ' | cut -c1-300 | head -60; echo "lint ended with ${PIPESTATUS[0]}"
find . -name 'lint-results*release*.txt' -exec tail -40 {} +
echo "== the tests of the two modules that hold it"; ./gradlew :system:testDebugUnitTest :app:testProbeUnitTest "-Pwindmill.googleClient=$name" 2>&1 | grep -E 'FAILED|BUILD|tests completed|error|What went wrong' -A4 | cut -c1-300 | head -60

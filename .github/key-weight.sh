#!/usr/bin/env bash
# The release as it is, and the one that keeps a key: what each weighs, and what its manifest says.
set -uo pipefail
cd apps/android || exit 1
tools=$ANDROID_HOME/build-tools/37.0.0
look() {
  local apk
  apk=$(find app/build/outputs/apk/release -name '*.apk')
  stat -c '%s bytes: %n' "$apk"
  unzip -l "$apk" | awk '{print $1, $4}' | sort -k2 >"$1.files"
  "$tools/aapt2" dump permissions "$apk" >"$1.permissions"
  "$tools/aapt2" dump xmltree --file AndroidManifest.xml "$apk" | sed 's/ (line=[0-9]*)//; s/@0x[0-9a-f]*/@…/' >"$1.manifest"
  unzip -l "$apk" | awk '/\.dex$/ {t += $1} END {print "dex", t}'
}
echo "== the switch off"
timeout 1500 ./gradlew -q :app:assembleRelease >off.log 2>&1; echo "ended with $?"; tail -5 off.log
look /tmp/off
echo "== the switch on"
timeout 1500 ./gradlew -q :app:assembleRelease -Pwindmill.restoreKey=true >on.log 2>&1; echo "ended with $?"; grep -vE '^\s*$|^\s+at ' on.log | cut -c1-300 | head -60
look /tmp/on
echo "== permissions"; diff /tmp/off.permissions /tmp/on.permissions
echo "== manifest"; diff /tmp/off.manifest /tmp/on.manifest | cut -c1-220
echo "== files that came, went or grew"; diff /tmp/off.files /tmp/on.files | head -60
echo "== check-app.sh release"; ./check-app.sh release; echo "check-app.sh ended with $?"
echo "== lint over the release that keeps a key"; timeout 1500 ./gradlew -q :app:lintRelease -Pwindmill.restoreKey=true 2>&1 | grep -vE '^\s*$|^\s+at ' | cut -c1-300 | head -40; echo "lint ended with ${PIPESTATUS[0]}"

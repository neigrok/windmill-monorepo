#!/bin/bash
# walks.sh <out> <runtime> <folder with new/ and today/> <file of walks>: a line of the file is a walk's name, its phone, its build and its cases; a phone stays for the lines that follow with the same one
set -uo pipefail
out=$1 runtime=$2 builds=$3; mkdir -p "$out"; type=; phone=; export TEST_RUNNER_LOOK=light
leave() { [ -z "$phone" ] || { xcrun simctl shutdown "$phone"; xcrun simctl delete "$phone"; }; }
while read -r name kind build cases <&3; do
  [ -n "$name" ] || continue
  if [ "$kind" != "$type" ]; then
    leave; type=$kind; phone=$(xcrun simctl create "Band $kind" "com.apple.CoreSimulator.SimDeviceType.$kind" "$runtime") || exit 1
    perl -e 'alarm 1200; exec @ARGV' xcrun simctl bootstatus "$phone" -b > /dev/null
    start=$SECONDS; until load=$(sysctl -n vm.loadavg | awk '{print int($2)}'); [ "$load" -lt 60 ] || [ $((SECONDS - start)) -ge ${SETTLE:-1200} ]; do sleep 15; done
    echo "$(date +%H:%M:%S) $kind is up, load $load"
  fi
  only=(); for each in $cases; do case $each in Windmill*) only+=("-only-testing:$each");; *) only+=("-only-testing:WindmillUITests/$each");; esac; done
  rm -f /tmp/windmill-probe.txt; began=$SECONDS; case $name in *flat*) export TEST_RUNNER_PROBE_FLAT=1;; *) unset TEST_RUNNER_PROBE_FLAT;; esac; case $name in *fed*) export TEST_RUNNER_PROBE_FED=1;; *) unset TEST_RUNNER_PROBE_FED;; esac; case $name in *slack*) export TEST_RUNNER_PROBE_SLACK=1;; *) unset TEST_RUNNER_PROBE_SLACK;; esac
  perl -e 'alarm shift; exec @ARGV' 2400 xcodebuild test-without-building -xctestrun "$(ls "$builds/$build"/*.xctestrun)" -destination "platform=iOS Simulator,id=$phone" \
    -parallel-testing-enabled NO -testLanguage en -testRegion US -resultBundlePath "$out/$name.xcresult" "${only[@]}" > "$out/$name.log" 2>&1 < /dev/null
  echo "== $name ends $? after $((SECONDS - began)) s"
  [ ! -f /tmp/windmill-probe.txt ] || mv /tmp/windmill-probe.txt "$out/$name.txt"
  echo "FRAMES $name: $(xcrun simctl spawn "$phone" log show --last "$((SECONDS - began + 5))s" --style compact --predicate 'eventMessage CONTAINS "multiple times per frame" AND subsystem == "com.apple.SwiftUI"' 2> /dev/null | grep -c "tried to update multiple")"
  if xcrun xcresulttool export attachments --path "$out/$name.xcresult" --output-path "$out/$name.export" > /dev/null 2>&1; then
    python3 - "$out/$name.export" "$out/$name.shots" <<'P'
import json,shutil,sys
from pathlib import Path
source,shots=map(Path,sys.argv[1:]); shots.mkdir()
for test in json.load(open(source/'manifest.json')):
    for a in test['attachments']:
        file=source/a['exportedFileName']
        if file.suffix.lower() in ('.png','.jpg','.jpeg','.heic'): shutil.copy(file,shots/a['suggestedHumanReadableName'])
P
  fi
  rm -rf "$out/$name.export" "$out/$name.xcresult"
  grep -aE "^PAGE|^COACH|^RACK|^LOAD|^PLACE|^INK|^GYM|^FADE|^KEYS|^SHAPE|^SWIPE|^LEFT|error: -|✘|Test run with|Test Case.*(passed|failed)" "$out/$name.log" | cut -c1-900
done 3< "$4"
leave

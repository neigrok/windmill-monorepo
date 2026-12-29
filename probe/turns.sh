#!/bin/bash
# turns.sh <out> <phone> <folder with a build in each folder> <file of turns> <second>: a line is a build and its cases, two lines are a
# pair, and no pair begins after that second of the clock. After each turn: what the test said, how the log moved, and for a red one its
# film and the screen's tree.
set -uo pipefail
out=$1 phone=$2 builds=$3 turn=0; mkdir -p "$out"; raw=$(mktemp -d)
within() { perl -e 'alarm shift; exec @ARGV' "$@"; }
while read -r build cases <&3; do
  [ -n "$build" ] || continue
  [ $((turn % 2)) = 0 ] && [ "$(date +%s)" -ge "$5" ] && { echo "== CUT: no time for another pair"; break; }
  turn=$((turn + 1)); name=$(printf '%02d-%s' "$turn" "$build")
  only=(); for each in $cases; do only+=("-only-testing:WindmillUITests/GymNightlyFlowTests/$each"); done
  within 60 xcrun simctl uninstall "$phone" works.windmill.app; within 60 xcrun simctl uninstall "$phone" works.windmill.app.uitests.xctrunner; sleep 5
  : > /tmp/windmill-log.txt; began=$SECONDS log=$out/$name.log result=$raw/$name.xcresult
  within 1200 xcodebuild test-without-building -xctestrun "$(ls "$builds/$build"/*.xctestrun)" \
    -destination "platform=iOS Simulator,id=$phone" -parallel-testing-enabled NO -maximum-concurrent-test-simulator-destinations 1 \
    -testLanguage en -testRegion US -test-timeouts-enabled YES -default-test-execution-time-allowance 600 \
    -resultBundlePath "$result" "${only[@]}" > "$log" 2>&1 < /dev/null
  ended=$?; cp /tmp/windmill-log.txt "$out/$name.why"
  echo "== turn $name ends $ended after $((SECONDS - began)) s, load $(sysctl -n vm.loadavg | awk '{print int($2)}')"
  grep -aE "error: -|Test Case.*(passed|failed|skipped)|^BARS" "$log" | cut -c1-300
  python3 -I probe/flings.py "$out/$name.why"; python3 -I probe/idles.py "$log"
  if grep -qaE "Test Case.*failed" "$log"; then
    within 180 xcrun xcresulttool export attachments --path "$result" --output-path "$out/$name.red" > /dev/null 2>&1; ls "$out/$name.red" | head
  fi
  rm -rf "$result"
done 3< "$4"
echo "== of $turn turns"; grep -aE "Test Case.*(passed|failed)" "$out"/*.log | sed -E "s/^.*\/[0-9]+-([0-9a-f]+)\.log:.* ([A-Za-z]+)\]' (passed|failed).*/\1 \2 \3/" | sort | uniq -c

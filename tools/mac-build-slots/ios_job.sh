#!/bin/bash
# ios_job.sh <checkout name> <commit> <folder> <lane> [names …]: one job on the build Mac. build-mac sends it there and runs it
# from the builder's home, one at a time.
set -uo pipefail
name=$1 commit=$2 folder=$3 lane=$4
shift 4

# Somebody works on that Mac: a job yields to them, and a build takes half the cores.
renice -n 10 $$ > /dev/null
workers=$(($(sysctl -n hw.ncpu) / 2))

exec 3<&0 < /dev/null
( while read -r -u 3; do :; done; kill -TERM 0 ) > /dev/null 2>&1 &
trap 'kill $! 2> /dev/null' EXIT

export PATH="$HOME/.local/bin:/Library/Frameworks/Python.framework/Versions/3.13/bin:$PATH"
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer TZ=UTC IOS_SENTRY_DSN=https://nonproduction@example.invalid/1
home=$HOME/windmill
tree=$home/trees/$name derived=$home/derived/$name out=$home/out
app=$tree/apps/ios/App

say() { echo "$(env -u TZ date +%H:%M:%S) $name $lane: $*"; }

check_out() {
  mkdir -p "$home/trees" "$home/derived"
  # A checkout nobody has used for two weeks goes, with its build.
  find "$home/trees" "$home/derived" -mindepth 1 -maxdepth 1 -mtime +14 -exec rm -rf {} +
  git --git-dir "$home/repo.git" worktree prune

  if [ ! -e "$tree/.git" ]; then git --git-dir "$home/repo.git" worktree add --quiet --detach "$tree" "$commit" || return; fi
  git -C "$tree" checkout --quiet --force --detach "$commit" && git -C "$tree" clean -fdq || return
  mkdir -p "$derived" && touch "$tree" "$derived"
}

build() {
  if [ "$(cat "$derived/built" 2> /dev/null)" = "$commit" ]; then say "already built"; return; fi
  rm -f "$derived/built" "$derived"/Build/Products/*.xctestrun

  python3 Tools/generate_project.py > "$out/project.log" 2>&1 || { cat "$out/project.log"; return 1; }

  local code
  xcodebuild build-for-testing -project Windmill.xcodeproj -scheme Windmill -destination 'generic/platform=iOS Simulator' \
    -derivedDataPath "$derived" -clonedSourcePackagesDirPath "$home/packages" -jobs $workers ARCHS=arm64 > "$out/build.log" 2>&1
  code=$?
  grep -E "error:|TEST BUILD" "$out/build.log" | sort -u | head -40
  [ $code -eq 0 ] || return $code

  python3 Tools/warning_gate.py --sources Sources --sources WorkoutActivityShared --sources WorkoutActivityWidget \
    --sources ../../WindmillKit "$derived" || return
  echo "$commit" > "$derived/built"
  say "built in $SECONDS s"
}

# The simulator stays up between jobs: a first start costs about twelve minutes. The repo's own tool prepares it, on the newest
# iOS this Mac has.
prepare_simulator() {
  python3 - "$app/Tools/prepare_simulator.py" "$home/simulator" "$1" 2> "$out/simulator.log" <<'PY'
import json
import runpy
import sys
from pathlib import Path

tool = runpy.run_path(sys.argv[1])
kept, attempt = Path(sys.argv[2]), int(sys.argv[3])
simctl = tool["simctl"]
devices = {device["udid"]: device["state"]
           for runtime in json.loads(simctl("list", "devices", "available", "--json"))["devices"].values() for device in runtime}
device = kept.read_text().strip() if kept.exists() else ""

if device not in devices:
    runtimes = [runtime for runtime in json.loads(simctl("list", "runtimes", "available", "--json"))["runtimes"]
                if runtime["platform"] == "iOS"]
    newest = max(runtimes, key=lambda runtime: [int(part) for part in runtime["version"].split(".")])
    device = simctl("create", "Windmill builder", tool["DEVICE_TYPE"], newest["identifier"], timeout=tool["DEVICE_SECONDS"])
    kept.write_text(device)
    devices[device] = "Shutdown"

if attempt > 1 and devices[device] == "Booted":
    simctl("shutdown", device)
    devices[device] = "Shutdown"

if devices[device] != "Booted":
    tool["prepare"](device, Path.home() / "Library/Developer/CoreSimulator/Devices")
    print("started")
PY
}

settle() {
  local waited=$SECONDS
  until [ "$(sysctl -n vm.loadavg | awk '{print int($2)}')" -lt 40 ] || [ $((SECONDS - waited)) -ge 900 ]; do sleep 5; done
}

run_tests() {
  local attempt code device started
  for attempt in 1 2; do
    started=$(prepare_simulator "$attempt") || { tail -5 "$out/simulator.log"; return 1; }
    if [ -n "$started" ]; then settle; say "the simulator started; $SECONDS s so far"; fi
    device=$(cat "$home/simulator")

    xcrun simctl uninstall "$device" works.windmill.app 2> /dev/null
    rm -rf "$out/$lane.xcresult"
    xcodebuild test-without-building -xctestrun "$(ls "$derived"/Build/Products/*.xctestrun)" \
      -destination "platform=iOS Simulator,id=$device" -resultBundlePath "$out/$lane.xcresult" "$@" > "$out/$lane.log" 2>&1
    code=$?

    # A simulator up for hours can stop answering before the first case: it is restarted and the lane runs once more.
    if [ $code -eq 0 ]; then break; fi
    grep -qE "Timed out waiting for AX loaded|test runner hung before establishing" "$out/$lane.log" || break
    say "the simulator no longer answers"
  done
  grep -E "✘|error:|Test Case.*(passed|failed)|Test run with|Executed [0-9]+ tests?|\*\* TEST" "$out/$lane.log" |
    grep -v CHHapticPattern | cut -c1-260 | awk '!seen[$0]++' | tail -60
  return $code
}

ui_options=(-parallel-testing-enabled NO -maximum-concurrent-test-simulator-destinations 1 -testLanguage en -testRegion US)

rm -rf "$out" && mkdir -p "$out"
check_out || { say "could not check out $commit"; exit 1; }
say "starts at $(git -C "$tree" log -1 --format='%h %s' | cut -c1-80)"

if [ "$lane" = run ]; then
  cd "$tree/$folder" || exit
  DERIVED_DATA=$derived SOURCE_PACKAGES=$home/packages BUILD_MAC_OUT=$out "$@"
  exit
fi

cd "$app" && build || exit
only=()
for test in "$@"; do only+=("-only-testing:$test"); done
case $lane in
  build) ;;
  unit)
    [ $# -gt 0 ] || only=(-only-testing:WindmillTests)
    run_tests "${only[@]}" ;;
  ui)
    run_tests "${ui_options[@]}" "${only[@]}" ;;
  smoke)
    selection=$(python3 Tools/ci_lanes.py lanes pull-request |
      python3 -c 'import json, sys; print(next(lane["ui"] for lane in json.load(sys.stdin) if lane["ui"]))') || exit
    read -r -a only <<< "$selection"
    run_tests "${ui_options[@]}" "${only[@]}" &&
      UI_TEST_SELECTION=$selection UI_TEST_LOG=$out/$lane.log python3 Tools/check_ui_results.py ;;
esac
code=$?
say "ends after $SECONDS s"
exit $code

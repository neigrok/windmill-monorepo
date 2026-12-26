#!/bin/bash
# THROWAWAY. probe.sh build | probe.sh run <name> <seconds> "<WM_PROBE>": the keyboards' figures on the build Mac, inside build-mac's `run` lane.
set -uo pipefail
out=$BUILD_MAC_OUT; what=$1; device=$(cat "$HOME/windmill/simulator")
if [ "$what" = build ]; then
  python3 Tools/generate_project.py > "$out/project.log" 2>&1 || { tail -5 "$out/project.log"; exit 1; }
  rm -f "$DERIVED_DATA"/Build/Products/*.xctestrun
  xcodebuild build-for-testing -project Windmill.xcodeproj -scheme Windmill -destination 'generic/platform=iOS Simulator' -derivedDataPath "$DERIVED_DATA" \
    -clonedSourcePackagesDirPath "$SOURCE_PACKAGES" ARCHS=arm64 COMPILER_INDEX_STORE_ENABLE=NO SWIFT_OPTIMIZATION_LEVEL=-O SWIFT_COMPILATION_MODE=wholemodule \
    GCC_OPTIMIZATION_LEVEL=s ENABLE_TESTABILITY=YES > "$out/build.log" 2>&1; code=$?
  grep -E "error:|TEST BUILD" "$out/build.log" | sort -u | cut -c1-300 | head -30
  echo "built $code in $SECONDS s; $(grep -c -- ' -O ' "$out/build.log") compiles with -O, $(grep -c -- ' -Onone ' "$out/build.log") with -Onone; $(du -sh "$DERIVED_DATA" | cut -f1); free $(df -g /System/Volumes/Data | tail -1 | awk '{print $4}') GB"
  exit $code
fi
name=$2 seconds=$3
[ "$(xcrun simctl list devices | grep "$device" | grep -c Booted)" = 1 ] || { xcrun simctl boot "$device"; perl -e 'alarm 900; exec @ARGV' xcrun simctl bootstatus "$device" > /dev/null; }
xcrun simctl uninstall "$device" works.windmill.app 2> /dev/null
rm -rf "$out/$name.xcresult"
TEST_RUNNER_WM_PROBE="$4 seconds=$seconds" perl -e 'alarm shift; exec @ARGV' $((seconds + 400)) xcodebuild test-without-building -xctestrun "$(ls "$DERIVED_DATA"/Build/Products/*.xctestrun)" \
  -destination "platform=iOS Simulator,id=$device" -parallel-testing-enabled NO -testLanguage en -testRegion US -resultBundlePath "$out/$name.xcresult" \
  -only-testing:WindmillUITests/KeyboardProbeTests/testKeyboards > "$out/$name.log" 2>&1; code=$?
echo "$name ends $code after $SECONDS s, load $(sysctl -n vm.loadavg)"
grep -aE "^PROBE|error: -" "$out/$name.log" | cut -c1-700
xcrun simctl uninstall "$device" works.windmill.app 2> /dev/null
exit 0

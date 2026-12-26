#!/bin/bash
# THROWAWAY. hosted.sh <name> <WindmillTests/Suite>: hosted tests over the built products, on the build Mac.
device=$(cat "$HOME/windmill/simulator"); out=$BUILD_MAC_OUT
[ "$(xcrun simctl list devices | grep "$device" | grep -c Booted)" = 1 ] || { xcrun simctl boot "$device"; perl -e 'alarm 900; exec @ARGV' xcrun simctl bootstatus "$device" > /dev/null; }
perl -e 'alarm shift; exec @ARGV' 900 xcodebuild test-without-building -xctestrun "$(ls "$DERIVED_DATA"/Build/Products/*.xctestrun)" -destination "platform=iOS Simulator,id=$device" \
  -parallel-testing-enabled NO -resultBundlePath "$out/$1.xcresult" -only-testing:"$2" > "$out/$1.log" 2>&1; code=$?
grep -aE "^SHAPE|recorded an issue|Restarting|Test run with|TEST EXECUTE" "$out/$1.log" | cut -c1-300
rm -rf "$out/$1.xcresult"; exit 0

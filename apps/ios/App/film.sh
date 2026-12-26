#!/bin/bash
# THROWAWAY. film.sh <name> <seconds> "<WM_PROBE>": a traced run of the probe on the build Mac, filmed.
device=$(cat "$HOME/windmill/simulator")
[ "$(xcrun simctl list devices | grep "$device" | grep -c Booted)" = 1 ] || { xcrun simctl boot "$device"; perl -e 'alarm 900; exec @ARGV' xcrun simctl bootstatus "$device" > /dev/null; }
xcrun simctl io "$device" recordVideo --codec h264 --force "$BUILD_MAC_OUT/$1.mov" > /dev/null 2>&1 & camera=$!
./probe.sh run "$1" "$2" "$3"
kill -INT $camera; wait $camera; ls -la "$BUILD_MAC_OUT"

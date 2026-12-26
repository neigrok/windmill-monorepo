#!/bin/bash
# THROWAWAY. tiny.sh <name> <seconds> [NAME=value …]: the tiny app, built and run on the build Mac.
name=$1 seconds=$2; shift 2; device=$(cat "$HOME/windmill/simulator"); app=$BUILD_MAC_OUT/Tiny.app
mkdir -p "$app"; cp tiny/Info.plist "$app/"
xcrun -sdk iphonesimulator swiftc -O -swift-version 6 -default-isolation MainActor -parse-as-library -target arm64-apple-ios18.0-simulator tiny/Tiny.swift -o "$app/Tiny" || exit 1
codesign -s - -f "$app"
[ "$(xcrun simctl list devices | grep "$device" | grep -c Booted)" = 1 ] || { xcrun simctl boot "$device"; perl -e 'alarm 900; exec @ARGV' xcrun simctl bootstatus "$device" > /dev/null; }
xcrun simctl install "$device" "$app"
env $(for pair in "$@"; do echo "SIMCTL_CHILD_$pair"; done) perl -e 'alarm shift; exec @ARGV' "$seconds" xcrun simctl launch --console --terminate-running-process "$device" probe.tiny > "$BUILD_MAC_OUT/$name.log" 2>&1
grep -a "^TRIAL" "$BUILD_MAC_OUT/$name.log"; xcrun simctl uninstall "$device" probe.tiny; rm -rf "$app"

#!/bin/bash
# THROWAWAY. prof.sh <name> <seconds> "<WM_PROBE>": a run of the probe with a sample of each launch beside it.
./profile.sh 273 "" "$BUILD_MAC_OUT/profiles" & watcher=$!
./probe.sh run "$1" "$2" "$3"
touch "$BUILD_MAC_OUT/profiles/stop"; wait $watcher; ls "$BUILD_MAC_OUT/profiles"

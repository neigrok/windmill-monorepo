#!/usr/bin/env bash
# Starts an emulator of an image on a Linux machine of GitHub's, for the drives beside it, and says how long its Android
# took to come up. Ends at once when the emulator is gone, when Android has had its time, or when Android came up and
# fell over again, and says which, with the last words of the one that fell.
#
#   drive/start-emulator.sh 'system-images;android-37.2;google_apis_ps16k;x86_64' <seconds>
set -euo pipefail

image=$1
allowed=$2

tools="$ANDROID_HOME/cmdline-tools/latest/bin"
adb="$ANDROID_HOME/platform-tools/adb"
log=emulator.log

# Left to themselves, avdmanager follows XDG_CONFIG_HOME, which GitHub sets, and the emulator does not.
export ANDROID_AVD_HOME="$HOME/.android/avd"

phone() {
  timeout 20 "$adb" shell "$@" 2>/dev/null || true
}

emulator_failed() {
  echo "start-emulator.sh: $1; the emulator's last lines:" >&2
  tail -60 "$log" >&2
  exit 1
}

android_failed() {
  echo "start-emulator.sh: Android came up and fell over: $1; what it says of its crashes:" >&2
  phone logcat -b crash -d | head -60 >&2
  exit 1
}

# The runner's own user may not open /dev/kvm, and without it the emulator is too slow to be of use.
echo 'KERNEL=="kvm", GROUP="kvm", MODE="0666", OPTIONS+="static_node=kvm"' | sudo tee /etc/udev/rules.d/99-kvm.rules >/dev/null
sudo udevadm control --reload-rules
sudo udevadm trigger --name-match=kvm

"$tools/sdkmanager" 'emulator' "$image" < <(yes 2>/dev/null) >/dev/null
mkdir -p "$ANDROID_AVD_HOME"
"$tools/avdmanager" create avd --name probe --package "$image" <<<no >/dev/null
if [[ ! -f "$ANDROID_AVD_HOME/probe.ini" ]]; then
  echo "start-emulator.sh: avdmanager made no device in $ANDROID_AVD_HOME, where the emulator looks" >&2
  exit 1
fi

# The plain device it makes has room for the newest Android and for nothing beside it, and keys below its screen in place
# of the system's bar, without which there is no gesture of Back.
sed -i -e 's/^disk.dataPartition.size=.*/disk.dataPartition.size=4G/' -e '/^hw.mainKeys *=/d' \
  "$ANDROID_AVD_HOME/probe.avd/config.ini"
echo 'hw.mainKeys=no' >>"$ANDROID_AVD_HOME/probe.avd/config.ini"

# Android from 16 QPR2 on reads the screen through the two features, and its display dies without them: "Assertion failed:
# !rcEnc->featureInfo()->hasReadColorBufferDma". An emulator that draws in software offers them only when told to.
nohup "$ANDROID_HOME/emulator/emulator" -avd probe -no-window -no-audio -no-boot-anim -no-snapshot -memory 4096 \
  -gpu swiftshader_indirect -feature GLDirectMem,HasSharedSlotsHostMemoryAllocator >"$log" 2>&1 &
emulator=$!

SECONDS=0
until [[ "$(phone getprop sys.boot_completed)" == 1 ]]; do
  kill -0 "$emulator" 2>/dev/null || emulator_failed "the emulator ended after $SECONDS s"
  (( SECONDS < allowed )) || emulator_failed "Android was not up after $SECONDS s"
  sleep 2
done
echo "start-emulator.sh: Android was up after $SECONDS s"

# The property stays 1 when Android falls over, so its services are asked too, once they have had time to fall.
sleep 10
kill -0 "$emulator" 2>/dev/null || emulator_failed "the emulator ended once Android was up"
[[ "$(phone getprop sys.boot_completed)" == 1 ]] || android_failed "it no longer says that it is up"

core='>>> (/system/bin/surfaceflinger|system_server|zygote64) <<<|EXCEPTION IN SYSTEM PROCESS'
fallen=$(phone logcat -b crash -d | grep -m1 -oE "$core" || true)
[[ -z "$fallen" ]] || android_failed "its crash log holds \"$fallen\""
[[ "$(phone pm path android)" == package:* ]] || android_failed "its package service does not answer"
echo "start-emulator.sh: its display, its system and its package service stand"

# Android 17 writes 300 lines a second with nobody at it, and the log of a failure has to go back to the drive's beginning.
phone logcat -G 16M

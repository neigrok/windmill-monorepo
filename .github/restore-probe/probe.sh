#!/usr/bin/env bash
# What Google's services do with a restore key: they make it, sign with it, move it to a phone set up from this one and let
# go of it, with nobody signed in to Google and no screen lock. The key is thrown away with the emulator. A backup holds its
# secret half, so of a backup only the sizes are told.
set -uo pipefail

apk=$1
app=works.windmill.app
out=$(mktemp -d)
adb="$ANDROID_HOME/platform-tools/adb"
transport=com.google.android.gms/.backup.migrate.service.D2dTransport
cloud=com.google.android.gms/.backup.BackupTransportService
store=content://com.google.android.gms.fileprovider/backup_testing_flows

phone() { timeout 90 "$adb" shell "$@" </dev/null 2>&1 | tr -d '\r'; }

# One ask of the app. Its answer is in $out/<name>.json and its end in one line here. A minute without one is an end too.
ask() {
  local name=$1 what=$2 cloud=${3:-false}
  local challenge
  challenge=$(printf '%-32s' "challenge of $name" | base64 | tr '+/' '-_' | tr -d '=\n')
  phone am start -W -n $app/.Probe --es "do" "$what" --es name "$name" --es challenge "$challenge" --ez cloud "$cloud" >"$out/$name.start"
  for _ in $(seq 1 60); do
    if timeout 20 "$adb" exec-out run-as $app cat "files/$name.json" </dev/null >"$out/$name.json" 2>/dev/null && jq -e .ended "$out/$name.json" >/dev/null 2>&1; then
      jq -r --arg name "$name" '"\($name): \(.ended[0:300]), \(.took) ms" + (if .answer and (.answer | startswith("{")) then ", id \(.answer | fromjson | .id)" else "" end)' "$out/$name.json"
      return
    fi
    sleep 1
  done
  echo "$name: no answer within 60 s; $(tail -3 "$out/$name.start" | tr '\n' ' ')"
  phone logcat -d -b crash | tail -15
}

same() {
  local first second
  first=$(jq -r '.answer // "{}" | fromjson | .id // "none"' "$out/$1.json" 2>/dev/null)
  second=$(jq -r '.answer // "{}" | fromjson | .id // "none"' "$out/$2.json" 2>/dev/null)
  if [[ "$first" == "$second" && "$first" != none ]]; then echo "  => $1 and $2 are ONE key"; else echo "  => $1 and $2 are NOT one key ($first, $second)"; fi
}

say() { printf '\n== %s\n' "$1"; }

say 'The phone'
phone getprop ro.build.fingerprint
phone dumpsys package com.google.android.gms | grep -E 'versionCode|versionName' | head -2
phone bmgr list transports

"$adb" install -t "$apk"
timeout 60 "$adb" exec-out run-as $app true

say 'No key yet'
ask none get

say 'A key that would go to the cloud, without a Google account or a lock'
ask to-the-cloud create true

say 'A key for a transfer alone, its signature, and a second key'
# On a phone that has just come up its services may still be fetching a part of themselves.
for _ in $(seq 1 6); do
  ask first create
  jq -e '.ended == "ok"' "$out/first.json" >/dev/null 2>&1 && break
  phone run-as $app rm files/first.json
  sleep 25
done
ask first-signed get
same first first-signed
ask first-signed-again get
ask second create
same first second
ask second-signed get
same second second-signed

say 'With the services stopped before'
phone am force-stop com.google.android.gms
ask after-stop get
same second after-stop

say 'Without a network'
phone svc wifi disable; phone svc data disable; sleep 5
phone 'ping -c1 -W3 8.8.8.8' | tail -2
ask offline-signed get
ask offline-made create
ask offline-made-signed get
same offline-made offline-made-signed
phone svc wifi enable; phone svc data enable; sleep 8

if (( $(phone getprop ro.build.version.sdk) >= 31 )); then
  say 'A phone set up from this one'
  phone "run-as $app sh -c 'echo kept > files/a-record; mkdir -p no_backup; echo kept > no_backup/a-mark'"
  phone bmgr enable true
  phone settings put secure backup_enable_testing_flows 1
  phone bmgr transport -c com.google.android.gms/.backup.component.D2dTransportService
  phone bmgr init $transport | tail -1
  phone settings put secure backup_testing_flows_type 0
  phone "bmgr backupnow @pm@ '$app' --non-incremental --monitor-verbose" | tail -4 | cut -c1-300
  for file in restore_token_file pm_backup app_backup auth_backup; do
    timeout 60 "$adb" exec-out content read --uri "$store/$file" </dev/null >"$out/$file" 2>"$out/$file.error"
    echo "$file: $(stat -c %s "$out/$file") bytes $(head -c 200 "$out/$file.error")"
  done

  "$adb" uninstall $app
  "$adb" install -t "$apk"
  ask new-before-its-copy get

  phone bmgr transport -c com.google.android.gms/.backup.component.D2dTransportService
  phone bmgr init $transport | tail -1
  phone bmgr transport -c $cloud
  for file in restore_token_file pm_backup app_backup auth_backup; do
    timeout 60 "$adb" shell content write --uri "$store/$file" <"$out/$file" 2>&1 | head -c 300
  done
  phone pm clear $app
  phone settings put secure backup_testing_flows_type 0
  token=$(python3 -c "print(format(int(open('$out/restore_token_file').read()), 'x'))")
  phone "bmgr restore $token '$app' --monitor-verbose" | tail -4 | cut -c1-300
  phone "run-as $app sh -c 'ls files no_backup'"
  ask new-phone get
  same offline-made new-phone
  ask new-phone-made create
  same new-phone new-phone-made
  ask new-phone-made-signed get
  same new-phone-made new-phone-made-signed

  phone settings put secure backup_enable_testing_flows 0
else
  say 'No way to play a transfer below Android 12'
fi

say "The app's data cleared, and the key let go"
phone pm clear $app
ask after-clear-data get
ask one-more create
ask let-go clear
ask after-let-go get

say "Google's answers, word for word (a key of this emulator alone)"
for file in "$out"/*.json; do
  echo "ANSWER $(basename "$file" .json) $(jq -c 'if .answer and (.answer | startswith("{")) then .answer | fromjson else {ended} end' "$file" 2>/dev/null)"
done
signer=$(find "$ANDROID_HOME/build-tools" -name apksigner | sort | tail -1)
echo "CERTIFICATE $("$signer" verify --print-certs "$apk" 2>/dev/null | grep -m1 -i 'SHA-256 digest')"

#!/usr/bin/env bash
# Checks a built app before it goes anywhere: check-app.sh <release|probe> [processors, as windmill.abis names them].
# Fails, naming each thing that is not so.
set -euo pipefail

BUILD="${1:?usage: check-app.sh <release|probe> [processors]}"

# The library for one processor as a phone receives it. Passing it stops the work for a look (android.md, Budgets). The
# probe's holds the shared cases and calls of its own, and goes to nobody, so its size is only told.
LIBRARY_BUDGET=7748000

# What an app may ask of the system, exactly. The first says when there is a network again, and the second reaches it. The last is the build's own, by which no other app reaches its receivers.
PERMISSIONS='android.permission.ACCESS_NETWORK_STATE
android.permission.INTERNET
android.permission.POST_NOTIFICATIONS
android.permission.POST_PROMOTED_NOTIFICATIONS
android.permission.RECORD_AUDIO
works.windmill.app.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION'

# What other apps can start, exactly: the app itself, its tile, which the system alone may bind, and what a library brings for the system.
EXPORTED='androidx.profileinstaller.ProfileInstallReceiver
works.windmill.app.MainActivity
works.windmill.app.outside.WorkoutTile'

# What Android takes along to a new phone, exactly: the stores, by the list it reads from Android 12 on and by the one of
# Android 11 (android.md §7.2).
COPIED='data-extraction-rules cloud-backup disableIfNoEncryptionCapabilities=true include domain="file" path="stores" device-transfer include domain="file" path="stores"'
COPIED_ON_11='full-backup-content include domain="file" path="stores" requireFlags="clientSideEncryption" include domain="file" path="stores" requireFlags="deviceToDeviceTransfer"'

# English and the seven others, as Android names its folders for them, and as the app names them to Android's own page,
# where Indonesian goes by its older code too.
LANGUAGES='()
(bn)
(de)
(es)
(fr)
(in)
(pt-rBR)
(ru)'
OFFERED='bn
de
en
es
fr
in
pt-BR
ru'

# The places a building machine keeps its files, which no library may name.
MACHINE_PATHS='(/Users/|/home/|/private/(tmp|var)/|/root/)'

# A library is bytes and not text, so it is searched as bytes.
export LC_ALL=C

cd "$(dirname "${BASH_SOURCE[0]}")"
processors="${2:-$(sed -n 's/^windmill\.abis=//p' gradle.properties)}"
cases='../../packages/api-contract'
case_files="$(sed -n 's/.*include_str!("[./]*api-contract\/\(.*\)").*/\1/p' ../../packages/products/crates/vectors/src/file.rs)"
[[ -n "$case_files" ]] || { echo "check-app.sh: no file of shared cases was found to look for" >&2; exit 1; }
sdk="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
build_tools="$sdk/build-tools/37.0.0"
llvm="$(echo "$sdk"/ndk/30.0.16248370/toolchains/llvm/prebuilt/*/bin)"

apk="$(find "app/build/outputs/apk/$BUILD" -name '*.apk')"
[[ -f "$apk" ]] || { echo "check-app.sh: the build named $BUILD has left no app, or more than one" >&2; exit 1; }
symbols="app/build/outputs/native-debug-symbols/$BUILD/native-debug-symbols.zip"
opened="$(mktemp -d)"
trap 'rm -rf "$opened"' EXIT
# The shrinker names res/a.xml and res/A.xml, which a Mac's disk holds for one file. None of them is read from there.
unzip -qo "$apk" -d "$opened/app"
unzip -q "$symbols" -d "$opened/symbols"
mkdir -p "$opened/app/lib"

broken=0
fail() {
  echo "check-app.sh: $1" >&2
  broken=1
}

# Runs a search for a part of the probe. Its own build must be found to hold it, so that the search is known to see it,
# and no other build may.
expect_probe() {
  local said="$1"
  shift
  if "$@"; then
    [[ "$BUILD" == probe ]] || fail "$said, and only the build named probe may"
  else
    [[ "$BUILD" != probe ]] || fail "it is not found that $said, so nothing is known of the other builds either"
  fi
}

build_id() { "$llvm/llvm-readelf" --notes "$1" 2>/dev/null | sed -n 's/.*Build ID: //p'; }

"$build_tools/zipalign" -c -P 16 4 "$apk" || fail "the app's libraries do not lie on pages of 16 KB in $apk"

held="$(ls "$opened/app/lib")"
[[ "$held" == "$(tr ',' '\n' <<<"$processors" | sort)" ]] ||
  fail "the app holds libraries for [${held//$'\n'/, }], and it was built for [${processors//,/, }]"

while IFS= read -r library; do
  while IFS= read -r alignment; do
    (( alignment >= 0x4000 )) || fail "$(basename "$library") is laid out for pages of $alignment, and a phone may have 0x4000"
  done < <("$llvm/llvm-readelf" --program-headers --wide "$library" | awk '$1 == "LOAD" {print $NF}')
done < <(find "$opened/app/lib" -name '*.so')

described="$(jq -r '.abilities[] | [.agent, .name, .description[:40]] | join("\t")' "$cases/gym/catalog-3.json")"

while IFS= read -r processor; do
  library="$opened/app/lib/$processor/libdevice_android.so"
  if [[ ! -f "$library" ]]; then
    fail "the app holds no libdevice_android.so for $processor, so it could not start on one"
    continue
  fi

  size="$(wc -c <"$library" | tr -d ' ')"
  told="the library for $processor is $size bytes"
  if [[ "$BUILD" == probe ]]; then
    echo "check-app.sh: $told"
  elif (( size <= LIBRARY_BUDGET )); then
    echo "check-app.sh: $told, on android-app ${LIBRARY_BEFORE:-not known}, and $((LIBRARY_BUDGET - size)) are left of its budget"
  else
    fail "$told, on android-app ${LIBRARY_BEFORE:-not known}, over its budget of $LIBRARY_BUDGET"
  fi

  if folder="$(strings "$library" | grep -m1 -oE "$MACHINE_PATHS.{0,60}")"; then
    fail "the library for $processor names a folder of the machine that built it: $folder"
  fi

  kept="$opened/symbols/$processor/libdevice_android.so.dbg"
  if [[ ! -f "$kept" || -z "$(build_id "$library")" || "$(build_id "$library")" != "$(build_id "$kept")" ]]; then
    fail "the symbols kept for $processor are not those of its library, so a crash in it could not be read"
  fi

  "$llvm/llvm-nm" --dynamic --defined-only "$library" >"$opened/exported"
  expect_probe "the library for $processor exports the probe's calls" grep -q probe "$opened/exported"
  expect_probe "the library for $processor holds the probe's Coach" grep -aqF 'probe.coach' "$library"
  while IFS= read -r file; do
    if ! first_case="$(grep -m1 -oE '"(name|why|url)": ?"[^"]+"' "$cases/$file")"; then
      fail "$file holds no name, reason or address of a case to look for, so nothing is known of it"
      continue
    fi
    # A file written close holds many on its first line.
    first_case="${first_case%%$'\n'*}"
    expect_probe "the library for $processor holds the cases of $file" grep -aqF -- "$first_case" "$library"
  done <<<"$case_files"

  # The build cuts what the catalog withholds from Coach. The abilities it offers are looked for too, so that the search is known to see one.
  while IFS=$'\t' read -r agent ability words; do
    if grep -aqF -- "$words" "$library"; then
      [[ "$agent" != withheld ]] || fail "the library for $processor describes $ability, which the catalog withholds from Coach"
    else
      [[ "$agent" == withheld ]] || fail "the library for $processor does not describe $ability to Coach in the catalog's words"
    fi
  done <<<"$described"
done < <(tr ',' '\n' <<<"$processors")

expect_probe "the app holds the probe's page" grep -aq 'works/windmill/app/probe/ProbeActivity' "$opened"/app/*.dex
expect_probe "the app may speak without TLS" grep -aqF 'only this machine is spoken to without TLS' "$opened"/app/*.dex
expect_probe "the app holds the gallery" grep -aq 'works/windmill/gallery/GalleryActivity' "$opened"/app/*.dex

asked="$("$build_tools/aapt2" dump permissions "$apk" | sed -n "s/^uses-permission: name='\([^']*\)'.*/\1/p" | sort)"
[[ "$asked" == "$(sort <<<"$PERMISSIONS")" ]] || fail "the app asks for ${asked//$'\n'/, }, and PERMISSIONS names what it may"

# A permission for the microphone alone would hide the app from whoever has none.
"$build_tools/aapt2" dump badging "$apk" >"$opened/badging"
grep -q "uses-feature-not-required: name='android.hardware.microphone'" "$opened/badging" ||
  fail "Google Play would not offer the app to a device without a microphone"

# The shrinker takes out a sentence that nothing says, and whatever is left of ours has every language.
"$build_tools/aapt2" dump resources "$apk" >"$opened/resources"
spoken=0
while IFS= read -r sentence; do
  held="$(awk -v wanted="string/$sentence" \
    '$1 == "resource" {here = $3 == wanted; next} here && /^ *\(/ {print $1}' "$opened/resources" | LC_ALL=C sort)"
  [[ -n "$held" ]] || continue
  spoken=$((spoken + 1))
  everywhere="$(grep -v 'sw600dp' <<<"$held")"
  [[ "$everywhere" == "$LANGUAGES" ]] || fail "the app says $sentence in ${everywhere//$'\n'/, } and not in its eight; () is English"

  # What names a phone has another sentence for a wide window, and that one has every language too.
  wide="$(sed -n 's/-\{0,1\}sw600dp//p' <<<"$held" | LC_ALL=C sort)"
  [[ -z "$wide" || "$wide" == "$LANGUAGES" ]] || fail "the app says $sentence for a wide window in ${wide//$'\n'/, } and not in its eight"
done < <(sed -n 's/^ *<string name="\([a-z_]*\)">.*/\1/p' ./*/src/main/res/values/strings.xml)
(( spoken > 0 )) || fail "no sentence of ours was found in the app, so nothing is known of its languages"

pages="$(awk '$1 == "resource" {here = $3 ~ /^xml\/.*locale_config$/; next} here && $2 == "(file)" {print $3}' \
  "$opened/resources")"
[[ -n "$pages" ]] || fail "the app names no languages for Android's own page"
for page in $pages; do
  offered="$("$build_tools/aapt2" dump xmltree --file "$page" "$apk" \
    | sed -n 's/.*android:name([^=]*="\([^"]*\)".*/\1/p' | LC_ALL=C sort)"
  [[ "$offered" == "$OFFERED" ]] || fail "Android's own page offers the app in ${offered//$'\n'/, }"
done

"$build_tools/aapt2" dump xmltree --file AndroidManifest.xml "$apk" >"$opened/manifest"
grep -q 'android:targetSdkVersion' "$opened/manifest" || fail "the app's manifest could not be read"

# The drives' eye reads every screen of a phone, so no build of the app may hold any of it. It is looked for in itself first, so
# that the search is known to see it.
eye='eye/build/outputs/apk/debug/eye-debug.apk'
[[ -f "$eye" ]] || { echo "check-app.sh: :eye:assembleDebug has not been built, so it is not known what to look for" >&2; exit 1; }
unzip -qo "$eye" -d "$opened/eye"
"$build_tools/aapt2" dump xmltree --file AndroidManifest.xml "$eye" >"$opened/eye/manifest"
holds_eye() { grep -aqF 'windmill-eye' "$1"/*.dex || grep -q 'E: instrumentation' "$2"; }
{ grep -aqF 'windmill-eye' "$opened"/eye/*.dex && grep -q 'E: instrumentation' "$opened/eye/manifest"; } ||
  fail "the eye's name is not found in the eye itself, so nothing is known of the app either"
! holds_eye "$opened/app" "$opened/manifest" || fail "the app holds the drives' eye, which reads every screen of a phone"

expect_probe "the manifest names network rules of its own" grep -q 'android:networkSecurityConfig' "$opened/manifest"
if grep -q 'android:usesCleartextTraffic' "$opened/manifest"; then
  fail "the manifest rules on traffic without encryption itself, where Android's own answer is no"
fi

# A list of what is copied, as the manifest names it by this attribute, in one line.
copied_by() {
  local id list
  id="$(sed -n "s/.*android:$1([^=]*=@\(0x[0-9a-f]*\).*/\1/p" "$opened/manifest")"
  list="$(awk -v wanted="$id" '$1 == "resource" {here = $2 == wanted; next} here && $2 == "(file)" {print $3}' "$opened/resources")"
  [[ -z "$list" ]] || "$build_tools/aapt2" dump xmltree --file "$list" "$apk" |
    sed -e 's/^ *[EA]: //' -e 's/ (line=.*//' -e 's/ (Raw: .*//' | paste -s -d ' ' -
}

if grep -q 'android:allowBackup(.*=true' "$opened/manifest"; then
  [[ "$(copied_by dataExtractionRules)" == "$COPIED" ]] ||
    fail "a new phone is given [$(copied_by dataExtractionRules)], and COPIED names what it may be"
  [[ "$(copied_by fullBackupContent)" == "$COPIED_ON_11" ]] ||
    fail "a new phone of Android 11 is given [$(copied_by fullBackupContent)], and COPIED_ON_11 names what it may be"
  grep -A1 'PROPERTY_USE_RESTRICTED_BACKUP_MODE' "$opened/manifest" | grep -q 'android:value(.*=true' ||
    fail "Android 16 and later may start the whole app while they copy its files, and it would write to them"
else
  fail "a new phone is given nothing, so whatever was not sent is lost with the old one"
fi

# Each part of the app stands with its attributes under it, and its name comes before what it is exported by.
exported="$(awk '$1 == "E:" {part = $2; name = ""}
  part ~ /^(activity|activity-alias|service|receiver|provider)$/ && /android:name\(/ {split($0, said, "\""); name = said[2]}
  part ~ /^(activity|activity-alias|service|receiver|provider)$/ && /android:exported\(.*=true/ {print name}' "$opened/manifest" | sort)"
[[ "$BUILD" == probe || "$exported" == "$(sort <<<"$EXPORTED")" ]] ||
  fail "other apps can start ${exported//$'\n'/, }, and EXPORTED names what they may"

./check-address.sh "$BUILD" || broken=1

if (( broken )); then
  exit 1
fi
echo "check-app.sh: $apk keeps its budget, its processors, its pages, its symbols, its permissions, its languages and what a new phone gets of it"

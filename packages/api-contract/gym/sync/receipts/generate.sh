#!/bin/sh
# Hashes the requests of digests.json with the C++ server's own code and writes the file again. README.md says when.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
backend=$(cd "$here/../../../../../backend" && pwd)
jsoncpp=${JSONCPP:-/opt/homebrew/opt/jsoncpp}
built=$(mktemp -d)
trap 'rm -rf "$built"' EXIT

${CXX:-c++} -std=c++20 -I "$backend" -I "$jsoncpp/include" \
  "$here/generate.cpp" \
  "$backend/platform/adapters/json/JsonText.cpp" \
  "$backend/platform/domain/sync/Digest.cpp" \
  "$backend/platform/domain/sync/Jcs.cpp" \
  -L "$jsoncpp/lib" -ljsoncpp -Wl,-rpath,"$jsoncpp/lib" -o "$built/generate"

# jsoncpp leaves a space after a name whose value starts on the next line.
"$built/generate" "$here/digests.json" > "$built/written.json"
sed 's/ *$//' "$built/written.json" > "$built/digests.json"
mv "$built/digests.json" "$here/digests.json"

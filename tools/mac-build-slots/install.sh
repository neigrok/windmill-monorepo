#!/bin/bash
# Copies the wrappers out of the checkout, whose branch may change at any time, and puts them before the real tools on PATH.
set -euo pipefail
tools=(cargo cmake swift xcodebuild xcrun)
source=$(cd "$(dirname "$0")" && pwd)
bin=$HOME/.local/bin
library=$HOME/.local/lib/mac-build-slots

for tool in "${tools[@]}"; do
  if [ -e "$bin/$tool" ] && [ "$(readlink "$bin/$tool")" != build-slot ]; then
    echo "$bin/$tool is not this wrapper; move it away first" >&2
    exit 1
  fi
done

# Every file and link is put in place by a rename, so a build that starts meanwhile finds the old one or the new one.
mkdir -p "$bin" "$library"
for file in build_slot.py build_mac.py ios_job.sh; do
  install -m 755 "$source/$file" "$library/.$file.new"
  mv "$library/.$file.new" "$library/$file"
done

link() {
  ln -sfn "$1" "$bin/.$2.new"
  mv "$bin/.$2.new" "$bin/$2"
}
link ../lib/mac-build-slots/build_slot.py build-slot
link ../lib/mac-build-slots/build_mac.py build-mac
for tool in "${tools[@]}"; do link build-slot "$tool"; done

for tool in "${tools[@]}"; do
  if [ "$(command -v "$tool")" != "$bin/$tool" ]; then
    echo "PATH finds $(command -v "$tool") before $bin/$tool" >&2
    exit 1
  fi
done
echo "installed; 'build-slot --waits' and 'build-mac --waits' show how long builds waited"

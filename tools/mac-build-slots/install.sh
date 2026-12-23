#!/bin/bash
# Copies the wrapper out of the checkout, whose branch may change at any time, and puts it before the real tools on PATH.
set -euo pipefail
tools=(cargo cmake swift xcodebuild xcrun)
source=$(cd "$(dirname "$0")" && pwd)/build_slot.py
bin=$HOME/.local/bin

for tool in "${tools[@]}"; do
  if [ -e "$bin/$tool" ] && [ "$(readlink "$bin/$tool")" != build-slot ]; then
    echo "$bin/$tool is not this wrapper; move it away first" >&2
    exit 1
  fi
done

mkdir -p "$bin"
install -m 755 "$source" "$bin/.build-slot.new"
mv "$bin/.build-slot.new" "$bin/build-slot"
for tool in "${tools[@]}"; do ln -sfn build-slot "$bin/$tool"; done

for tool in "${tools[@]}"; do
  if [ "$(command -v "$tool")" != "$bin/$tool" ]; then
    echo "PATH finds $(command -v "$tool") before $bin/$tool" >&2
    exit 1
  fi
done
echo "installed; 'build-slot --waits' shows how long builds waited"

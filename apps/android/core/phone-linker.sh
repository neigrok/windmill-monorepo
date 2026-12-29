#!/bin/sh
# Links the library for a phone, as rustc asks it to: PHONE_CLANG is the compiler of the NDK that does the work.
#
# UniFFI writes a description and a checksum of every call into the library, and exports each. Only the generator of the
# Kotlin reads the descriptions, and it runs here, where the checksums are compared too (build.gradle.kts). So neither is
# exported by a phone's library: the checksums fall away as code nobody calls, and phone-library.ld moves the
# descriptions to the symbols, which stay here.
set -eu

exports=''
for argument; do
  case "$argument" in
    -Wl,--version-script=*) exports="${argument#-Wl,--version-script=}" ;;
  esac
done
[ -f "$exports" ] || { echo "phone-linker.sh: rustc names no file of what the library exports" >&2; exit 1; }

# The file is rustc's own, written for this link alone and thrown away after it.
grep -v -e UNIFFI_META_ -e uniffi_device_android_checksum_ "$exports" >"$exports.phone"
mv "$exports.phone" "$exports"

exec "$PHONE_CLANG" "$@" "-Wl,-T,$(dirname "$0")/phone-library.ld"

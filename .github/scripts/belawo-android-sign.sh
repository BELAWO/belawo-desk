#!/usr/bin/env bash
# BELAWO: zipaligns and signs one Android APK with apksigner (v1 + v2 + v3 as the minSdk allows)
# and verifies the result.
#
# Usage: belawo-android-sign.sh <in.apk> <out.apk>
# Environment (all required, passed by the workflow; the passwords are never put on the command line):
#   BELAWO_KEYSTORE_FILE   path of the PKCS12 keystore
#   BELAWO_KEY_ALIAS       key alias inside the keystore
#   BELAWO_KS_PASS         keystore password
#   BELAWO_KEY_PASS        key password (for PKCS12 identical to the keystore password)
# Optional: BELAWO_BUILD_TOOLS_DIR (default: newest build-tools of the Android SDK on the runner)
#
# The keystore type is passed explicitly (--ks-type PKCS12): the BELAWO keystore is PKCS12, not JKS.
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <in.apk> <out.apk>" >&2
  exit 2
fi
IN_APK="$1"
OUT_APK="$2"

for var in BELAWO_KEYSTORE_FILE BELAWO_KEY_ALIAS BELAWO_KS_PASS BELAWO_KEY_PASS; do
  if [ -z "${!var:-}" ]; then
    echo "::error::$var is not set" >&2
    exit 1
  fi
done

if [ -z "${BELAWO_BUILD_TOOLS_DIR:-}" ]; then
  SDK_DIR="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/usr/local/lib/android/sdk}}"
  newest="$(ls "$SDK_DIR/build-tools" | sort -V | tail -n 1)"
  BELAWO_BUILD_TOOLS_DIR="$SDK_DIR/build-tools/$newest"
fi
ZIPALIGN="$BELAWO_BUILD_TOOLS_DIR/zipalign"
APKSIGNER="$BELAWO_BUILD_TOOLS_DIR/apksigner"
echo "build-tools: $BELAWO_BUILD_TOOLS_DIR"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# zipalign must run before apksigner (apksigner does not change the alignment, zipalign would
# invalidate the signature).
"$ZIPALIGN" -f -p 4 "$IN_APK" "$WORK/aligned.apk"

"$APKSIGNER" sign \
  --ks "$BELAWO_KEYSTORE_FILE" \
  --ks-type PKCS12 \
  --ks-key-alias "$BELAWO_KEY_ALIAS" \
  --ks-pass env:BELAWO_KS_PASS \
  --key-pass env:BELAWO_KEY_PASS \
  --out "$OUT_APK" \
  "$WORK/aligned.apk"

"$ZIPALIGN" -c -p 4 "$OUT_APK"
"$APKSIGNER" verify --verbose --print-certs "$OUT_APK"

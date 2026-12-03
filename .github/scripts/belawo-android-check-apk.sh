#!/usr/bin/env bash
# BELAWO: checks application id, version and label of a built APK with aapt2.
# Usage: belawo-android-check-apk.sh <apk> <expected versionCode> <expected versionName>
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 <apk> <versionCode> <versionName>" >&2
  exit 2
fi
APK="$1"
EXPECTED_CODE="$2"
EXPECTED_NAME="$3"
EXPECTED_ID="at.belawo.desk"
EXPECTED_LABEL="BELAWO Desk"

SDK_DIR="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/usr/local/lib/android/sdk}}"
AAPT2="$SDK_DIR/build-tools/$(ls "$SDK_DIR/build-tools" | sort -V | tail -n 1)/aapt2"

badging="$("$AAPT2" dump badging "$APK")"
package_line="$(grep -m1 '^package:' <<<"$badging")"
label_line="$(grep -m1 '^application-label:' <<<"$badging")"
echo "$package_line"
echo "$label_line"

fail=0
check() { # <what> <expected> <line> <sed expression extracting the actual value>
  local actual
  actual="$(sed -nE "$4" <<<"$3")"
  if [ "$actual" != "$2" ]; then
    echo "::error::$1 is '$actual', expected '$2'"
    fail=1
  fi
}
check "applicationId" "$EXPECTED_ID" "$package_line" "s/.* name='([^']*)'.*/\1/p"
check "versionCode" "$EXPECTED_CODE" "$package_line" "s/.* versionCode='([^']*)'.*/\1/p"
check "versionName" "$EXPECTED_NAME" "$package_line" "s/.* versionName='([^']*)'.*/\1/p"
check "label" "$EXPECTED_LABEL" "$label_line" "s/^application-label:'([^']*)'.*/\1/p"
exit "$fail"

#!/usr/bin/env bash
# BELAWO: generates update-android.json, the manifest of the Android update notice in the app
# (format and checks: libs/belawo_update_core/src/android.rs).
#
# Usage: belawo-android-manifest.sh [--allow-unpinned-signer] <tag> <out.json> <abi>=<signed.apk>...
#   <tag>   v<version>-b<build>, e.g. v1.5.3-b3
#   --allow-unpinned-signer  only for the CI self-test with a throwaway key; never for a release
#
# Per APK: size, SHA256 and the signing certificate (apksigner). The certificate of every APK must
# be the single one hard-wired in the app (PINNED_SIGNER_SHA256 in android.rs, read from there, so
# the value exists exactly once). A release signed with anything else is refused here, before it
# can be published.
set -euo pipefail

ALLOW_UNPINNED=0
if [ "${1:-}" = "--allow-unpinned-signer" ]; then
  ALLOW_UNPINNED=1
  shift
fi
if [ "$#" -lt 3 ]; then
  echo "usage: $0 [--allow-unpinned-signer] <tag> <out.json> <abi>=<apk>..." >&2
  exit 2
fi
TAG="$1"
OUT="$2"
shift 2

# Must match RELEASE_URL_PREFIX in libs/belawo_update_core/src/lib.rs.
DOWNLOAD_BASE_URL="https://github.com/BELAWO/belawo-desk/releases/download"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"

if [[ ! "${TAG}" =~ ^v([0-9]+)\.([0-9]+)\.([0-9]+)-b(0|[1-9][0-9]{0,8})$ ]]; then
  echo "::error::tag '${TAG}' must look like v<version>-b<build>" >&2
  exit 1
fi
MAJOR="${BASH_REMATCH[1]}"
MINOR="${BASH_REMATCH[2]}"
PATCH="${BASH_REMATCH[3]}"
BUILD="${BASH_REMATCH[4]}"
VERSION="${MAJOR}.${MINOR}.${PATCH}"
if [ "${MINOR}" -ge 100 ] || [ "${PATCH}" -ge 100 ] || [ "${BUILD}" -ge 100 ]; then
  echo "::error::versionCode scheme needs minor < 100, patch < 100 and build < 100" >&2
  exit 1
fi
# Same formula as "Derive BELAWO version" in belawo-android.yml.
VERSION_CODE=$(( (MAJOR * 10000 + MINOR * 100 + PATCH) * 100 + BUILD ))

PINNED="$(sed -n '/PINNED_SIGNER_SHA256: &str/,/;/p' "${ROOT}/libs/belawo_update_core/src/android.rs" | grep -oE '[0-9A-F]{64}' || true)"
if [ "${#PINNED}" -ne 64 ]; then
  echo "::error::could not read PINNED_SIGNER_SHA256 from android.rs" >&2
  exit 1
fi

if [ -z "${BELAWO_BUILD_TOOLS_DIR:-}" ]; then
  SDK_DIR="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/usr/local/lib/android/sdk}}"
  BELAWO_BUILD_TOOLS_DIR="${SDK_DIR}/build-tools/$(ls "${SDK_DIR}/build-tools" | sort -V | tail -n 1)"
fi
APKSIGNER="${BELAWO_BUILD_TOOLS_DIR}/apksigner"

SIGNER=""
ABIS=()
JQ_ARGS=()
JQ_FILTER='{version: $version, build: $build, version_code: $version_code, published: $published, signer_sha256: $signer, android: ({}'
for pair in "$@"; do
  abi="${pair%%=*}"
  apk="${pair#*=}"
  if [[ ! "${abi}" =~ ^(arm64-v8a|armeabi-v7a)$ ]] || [ ! -f "${apk}" ]; then
    echo "::error::bad argument '${pair}' (expected <arm64-v8a|armeabi-v7a>=<existing apk>)" >&2
    exit 1
  fi
  # `apksigner verify` exits non-zero unless the signature is valid.
  certs="$("${APKSIGNER}" verify --print-certs "${apk}")"
  # apksigner prints "Signer #1 certificate ...", "Signer (minSdkVersion=..) certificate ..." or "V3.0 Signer: certificate
  # ..." for v3 signatures, depending on its version; the same certificate may appear several times.
  digest="$(sed -nE 's/^.*Signer.*certificate SHA-256 digest: ([0-9a-fA-F]{64})$/\1/p' <<<"${certs}" | tr 'a-f' 'A-F' | sort -u)"
  if [ "${#digest}" -ne 64 ]; then
    echo "::error::${apk} must have exactly one signing certificate (found: '${digest}')" >&2
    echo "${certs}" >&2
    exit 1
  fi
  if [ -n "${SIGNER}" ] && [ "${SIGNER}" != "${digest}" ]; then
    echo "::error::the APKs are signed with different certificates" >&2
    exit 1
  fi
  SIGNER="${digest}"
  key="${abi//-/_}"
  base="BELAWO-Desk-${VERSION}-b${BUILD}-${abi}.apk"
  JQ_ARGS+=(--arg "${key}_url" "${DOWNLOAD_BASE_URL}/${TAG}/${base}"
            --arg "${key}_sha" "$(sha256sum "${apk}" | cut -d' ' -f1)"
            --argjson "${key}_size" "$(stat -c%s "${apk}")")
  JQ_FILTER+=" + {\"${abi}\": {url: \$${key}_url, sha256: \$${key}_sha, size: \$${key}_size}}"
  ABIS+=("${abi}")
done
JQ_FILTER+=")}"

if [ "${SIGNER}" != "${PINNED}" ]; then
  if [ "${ALLOW_UNPINNED}" -eq 1 ]; then
    echo "::notice::self-test: signer ${SIGNER} is not the pinned release certificate (allowed here)"
  else
    echo "::error::the APKs are signed with ${SIGNER}, not with the pinned release certificate ${PINNED}" >&2
    exit 1
  fi
fi

jq -n \
  --arg version "${VERSION}" --argjson build "${BUILD}" --argjson version_code "${VERSION_CODE}" \
  --arg published "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --arg signer "${SIGNER}" \
  "${JQ_ARGS[@]}" "${JQ_FILTER}" > "${OUT}"
cat "${OUT}"

#!/usr/bin/env bash
set -euo pipefail

PROFILE="${1:-release}"
if [[ "${PROFILE}" != "debug" && "${PROFILE}" != "release" ]]; then
    echo "Usage: $0 [debug|release] [output_dmg_path]" >&2
    exit 1
fi

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_DIR="${REPO_ROOT}/target/${PROFILE}/3suRfing.app"
VOL_NAME="3suRfing"

if [[ $# -ge 2 && -n "${2}" ]]; then
    OUT_DIR="$(dirname "${2}")"
    mkdir -p "${OUT_DIR}"
    OUT_DMG="$(cd "${OUT_DIR}" && pwd)/$(basename "${2}")"
else
    OUT_DMG="${REPO_ROOT}/target/${PROFILE}/3suRfing-macos-arm64.dmg"
    mkdir -p "$(dirname "${OUT_DMG}")"
fi

if [[ ! -d "${APP_DIR}" || ! -x "${APP_DIR}/Contents/MacOS/3suRfing" ]]; then
    "${REPO_ROOT}/scripts/bundle_macos.sh" "${PROFILE}"
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/3surfing-dmg.XXXXXX")"
trap 'rm -rf "${WORK_DIR}"' EXIT

STAGE_DIR="${WORK_DIR}/stage"
TMP_DMG="${WORK_DIR}/3suRfing-macos-arm64.dmg"

mkdir -p "${STAGE_DIR}"
ditto "${APP_DIR}" "${STAGE_DIR}/3suRfing.app"
ln -s /Applications "${STAGE_DIR}/Applications"

hdiutil create -volname "${VOL_NAME}" -srcfolder "${STAGE_DIR}" -ov -format UDZO "${TMP_DMG}"
hdiutil verify "${TMP_DMG}"

mv -f "${TMP_DMG}" "${OUT_DMG}"

echo "Packaged DMG: ${OUT_DMG}"
du -sh "${OUT_DMG}"

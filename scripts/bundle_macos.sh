#!/usr/bin/env bash
set -euo pipefail

PROFILE="${1:-release}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_PATH="${REPO_ROOT}/target/${PROFILE}/3suRfing"
APP_DIR="${REPO_ROOT}/target/${PROFILE}/3suRfing.app"
CONTENTS_DIR="${APP_DIR}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"

if [[ "${PROFILE}" != "debug" && "${PROFILE}" != "release" ]]; then
    echo "Usage: $0 [debug|release]" >&2
    exit 1
fi

WORKSPACE_VERSION="$(awk '
    /^\[workspace\.package\][[:space:]]*$/ { in_section = 1; next }
    /^\[/ { in_section = 0 }
    in_section && /^[[:space:]]*version[[:space:]]*=/ {
        sub(/^[^"]*"/, "")
        sub(/".*$/, "")
        gsub(/\r/, "")
        print
        exit
    }
' "${REPO_ROOT}/Cargo.toml")"

if [[ -z "${WORKSPACE_VERSION}" || ! "${WORKSPACE_VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+ ]]; then
    echo "ERROR: Invalid or missing [workspace.package] version in ${REPO_ROOT}/Cargo.toml: '${WORKSPACE_VERSION}'" >&2
    exit 1
fi

if [[ ! -x "${BIN_PATH}" ]]; then
    if [[ "${PROFILE}" == "release" ]]; then
        cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" -p app --release
    else
        cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" -p app
    fi
fi

rm -rf "${APP_DIR}"
mkdir -p "${MACOS_DIR}" "${RESOURCES_DIR}"

cp "${BIN_PATH}" "${MACOS_DIR}/3suRfing"
chmod +x "${MACOS_DIR}/3suRfing"
cp "${REPO_ROOT}/assets/Info.plist" "${CONTENTS_DIR}/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString ${WORKSPACE_VERSION}" "${CONTENTS_DIR}/Info.plist"
cp "${REPO_ROOT}/assets/AppIcon.icns" "${RESOURCES_DIR}/AppIcon.icns"

codesign --force --deep --sign - "${APP_DIR}"
codesign --verify --deep --strict "${APP_DIR}"

echo "Bundled: ${APP_DIR}"
du -sh "${APP_DIR}"

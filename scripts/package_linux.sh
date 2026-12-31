#!/usr/bin/env bash
set -euo pipefail

PROFILE="${1:-release}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${2:-${REPO_ROOT}/target/${PROFILE}}"
BIN_PATH="${REPO_ROOT}/target/${PROFILE}/3suRfing"
DESKTOP_SRC="${REPO_ROOT}/assets/linux/3suRfing.desktop"
ICON_SRC="${REPO_ROOT}/assets/linux/3suRfing.png"
APPIMAGETOOL="${APPIMAGETOOL:-appimagetool}"

if [[ "${PROFILE}" != "debug" && "${PROFILE}" != "release" ]]; then
    echo "Usage: $0 [debug|release] [out_dir]" >&2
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

mkdir -p "${OUT_DIR}"
OUT_DIR_ABS="$(cd "${OUT_DIR}" && pwd)"

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "${STAGE_DIR}"' EXIT

# Build AppImage (bundling only xkbcommon/xkbcommon-x11/xcb-xkb)
APPDIR="${STAGE_DIR}/AppDir"
mkdir -p "${APPDIR}/usr/bin" "${APPDIR}/usr/lib"
install -m 0755 "${BIN_PATH}" "${APPDIR}/usr/bin/3suRfing"

LDD_OUTPUT="$(ldd "${BIN_PATH}")"
for lib in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1; do
    lib_path="$(awk -v target="${lib}" '$1 == target && $2 == "=>" && $3 ~ /^\// { print $3; exit }' <<< "${LDD_OUTPUT}")"
    if [[ -z "${lib_path}" || ! -f "${lib_path}" ]]; then
        echo "ERROR: Required shared library '${lib}' not found in ldd output for ${BIN_PATH}" >&2
        exit 1
    fi
    cp -L "${lib_path}" "${APPDIR}/usr/lib/${lib}"
done

install -m 0644 "${DESKTOP_SRC}" "${APPDIR}/3suRfing.desktop"
install -m 0644 "${ICON_SRC}" "${APPDIR}/3suRfing.png"
ln -s "3suRfing.png" "${APPDIR}/.DirIcon"

cat > "${APPDIR}/AppRun" <<'EOF'
#!/bin/sh
set -eu
HERE="$(dirname "$(readlink -f "$0")")"
export LD_LIBRARY_PATH="${HERE}/usr/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}"
exec "${HERE}/usr/bin/3suRfing" "$@"
EOF
chmod 0755 "${APPDIR}/AppRun"

APPIMAGE_PATH="${OUT_DIR_ABS}/3suRfing-linux-x86_64.AppImage"
if [[ "${APPIMAGETOOL}" == *.AppImage ]]; then
    ARCH=x86_64 "${APPIMAGETOOL}" --appimage-extract-and-run "${APPDIR}" "${APPIMAGE_PATH}"
else
    ARCH=x86_64 "${APPIMAGETOOL}" "${APPDIR}" "${APPIMAGE_PATH}"
fi
chmod +x "${APPIMAGE_PATH}"
echo "Packaged: ${APPIMAGE_PATH}"

# Build .deb package via dpkg-deb
DEB_ROOT="${STAGE_DIR}/deb"
mkdir -p \
    "${DEB_ROOT}/DEBIAN" \
    "${DEB_ROOT}/usr/bin" \
    "${DEB_ROOT}/usr/share/applications" \
    "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps"

install -m 0755 "${BIN_PATH}" "${DEB_ROOT}/usr/bin/3suRfing"
install -m 0644 "${DESKTOP_SRC}" "${DEB_ROOT}/usr/share/applications/3suRfing.desktop"
install -m 0644 "${ICON_SRC}" "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps/3suRfing.png"

cat > "${DEB_ROOT}/DEBIAN/control" <<EOF
Package: 3surfing
Version: ${WORKSPACE_VERSION}
Architecture: amd64
Section: net
Priority: optional
Maintainer: YeeNg <yeeng@users.noreply.github.com>
Depends: libc6, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libxcb-xkb1
Recommends: libvulkan1, libfontconfig1
Description: Pure-Rust China Telecom campus network (ESurfing) desktop client
EOF

DEB_PATH="${OUT_DIR_ABS}/3suRfing-linux-x86_64.deb"
dpkg-deb --build --root-owner-group "${DEB_ROOT}" "${DEB_PATH}"
echo "Packaged: ${DEB_PATH}"
ls -lh "${APPIMAGE_PATH}" "${DEB_PATH}"

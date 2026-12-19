#!/usr/bin/env bash
# Fetches the pinned static ffmpeg for a platform, checked against its
# SHA-256, into the target directory, and prints the path of its executable,
# with its LICENSE.txt beside it. The release serves the Linux ones to
# contestant machines at /downloads/ffmpeg, so the capture agent needs no
# ffmpeg of the machine's own; CI runs the Windows one under the agent on a
# Windows runner. A fetched copy is reused.
#
#   scripts/fetch-ffmpeg.sh linux-x86_64
#
# The build is BtbN/FFmpeg-Builds' gpl variant: one static executable with
# libx264, and x11grab and v4l2 on Linux or gdigrab and dshow on Windows.
# It is a month's last build, which that project keeps for two years;
# FFMPEG-NOTICE.txt in plugins/studio/feeds names its sources.
# BROCCOLI_FFMPEG_BASE overrides the download base, such as a mirror.
set -euo pipefail

TAG="autobuild-2026-11-30-12-45"
BUILD="ffmpeg-n8.1.3-1018-g945159fc5b"
BASE="${BROCCOLI_FFMPEG_BASE:-https://github.com/BtbN/FFmpeg-Builds/releases/download}"

platform="${1:?usage: $0 PLATFORM (linux-x86_64, linux-aarch64 or windows-x86_64)}"
EXT=""
ARCHIVE_EXT="tar.xz"
CAPTURE=(x11grab v4l2)
case "${platform}" in
  linux-x86_64) NAME="${BUILD}-linux64-gpl-8.1"
    SHA=3bd3f0fbc19de29dc1ab395ca8539cd4f202d6a95be6a7ff7a8e2ddb966f92da ;;
  linux-aarch64) NAME="${BUILD}-linuxarm64-gpl-8.1"
    SHA=ecc3b94e08441bbb1d1ed4e1d27c6000d8f8e7069a74661db639b8228fce6fdd ;;
  windows-x86_64) NAME="${BUILD}-win64-gpl-8.1" EXT=".exe" ARCHIVE_EXT="zip"
    CAPTURE=(gdigrab dshow)
    SHA=69f58130894c67902d03a475cc3faec8ed621118f803b32a954d430035762264 ;;
  *) echo "error: no pinned ffmpeg for ${platform}" >&2; exit 1 ;;
esac

# Unzips the named members of a zip into a directory. Git Bash on Windows
# has no unzip, and Windows' own tar reads zip.
unzip_into() {
  local archive="$1" dir="$2"
  shift 2
  if command -v unzip >/dev/null 2>&1; then
    unzip -q -o "${archive}" "$@" -d "${dir}"
  else
    "$(cygpath -u "${SYSTEMROOT}")/System32/tar.exe" -xf "$(cygpath -w "${archive}")" \
      -C "$(cygpath -w "${dir}")" "$@"
  fi
}

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIR="${CARGO_TARGET_DIR:-${ROOT_DIR}/target}/test-tools/ffmpeg-${TAG}-${platform}"
BIN="${DIR}/ffmpeg${EXT}"
if [[ ! -x "${BIN}" || ! -f "${DIR}/LICENSE.txt" ]]; then
  mkdir -p "${DIR}"
  ARCHIVE="${DIR}/ffmpeg.${ARCHIVE_EXT}"
  curl -fsSL --retry 3 -o "${ARCHIVE}" "${BASE}/${TAG}/${NAME}.${ARCHIVE_EXT}"
  if ! echo "${SHA}  ${ARCHIVE}" | sha256sum -c --status 2>/dev/null &&
    ! echo "${SHA}  ${ARCHIVE}" | shasum -a 256 -c --status 2>/dev/null; then
    rm -f "${ARCHIVE}"
    echo "error: ffmpeg ${TAG} (${platform}) does not match its pinned SHA-256" >&2
    exit 1
  fi
  if [[ -n "${EXT}" ]]; then
    unzip_into "${ARCHIVE}" "${DIR}" "${NAME}/bin/ffmpeg.exe" "${NAME}/LICENSE.txt"
    mv "${DIR}/${NAME}/bin/ffmpeg.exe" "${BIN}"
    mv "${DIR}/${NAME}/LICENSE.txt" "${DIR}/LICENSE.txt"
    rm -r "${DIR:?}/${NAME}"
  else
    tar -xJf "${ARCHIVE}" -C "${DIR}" --strip-components=1 \
      "${NAME}/bin/ffmpeg" "${NAME}/LICENSE.txt"
    mv "${DIR}/bin/ffmpeg" "${BIN}"
    rmdir "${DIR}/bin"
  fi
  rm -f "${ARCHIVE}"
fi

# On a machine that runs it, check it has what the capture agent asks of it.
if "${BIN}" -hide_banner -version >/dev/null 2>&1; then
  encoders="$("${BIN}" -hide_banner -encoders)"
  muxers="$("${BIN}" -hide_banner -muxers)"
  devices="$("${BIN}" -hide_banner -devices)"
  for need in "encoders libx264" "muxers rtsp" "muxers tee" \
    "devices ${CAPTURE[0]}" "devices ${CAPTURE[1]}"; do
    set -- ${need}
    if ! grep -qw "$2" <<<"${!1}"; then
      echo "error: the pinned ffmpeg (${platform}) lists no $2 among its $1" >&2
      exit 1
    fi
  done
fi
echo "${BIN}"

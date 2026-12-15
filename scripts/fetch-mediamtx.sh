#!/usr/bin/env bash
# Fetches the pinned MediaMTX release, checked against its SHA-256, into
# the target directory, and prints the path of its executable, with its
# LICENSE beside it. The studio relay's end-to-end test runs it
# (`MEDIAMTX`), and the release bundle ships it; a fetched copy is reused.
#
#   MEDIAMTX="$(scripts/fetch-mediamtx.sh)" cargo test -p studio-e2e
#
# BROCCOLI_MEDIAMTX_BASE overrides the download base, such as a mirror.
set -euo pipefail

VERSION="v1.22.1"
BASE="${BROCCOLI_MEDIAMTX_BASE:-https://github.com/bluenviron/mediamtx/releases/download}"

case "$(uname -s)/$(uname -m)" in
  Linux/x86_64) PLATFORM=linux_amd64
    SHA=654fefeaefacec7af6b439ab918cddef24189111a50a6df23ee29aa0c0c31d13 ;;
  Linux/aarch64 | Linux/arm64) PLATFORM=linux_arm64
    SHA=8e87db9faa4f875a1edbae708cfc817ded30ea24a0a249a7f30ae46015d53bf7 ;;
  Darwin/x86_64) PLATFORM=darwin_amd64
    SHA=f6b1df4e97b18c1e0ca1a76e4f687c2afcb78b4c49521680565b28262204ad51 ;;
  Darwin/arm64) PLATFORM=darwin_arm64
    SHA=eb73011e3fc8ad2e709bf962e7101417cfcf700d465125d55686bbe6a50e85ce ;;
  *) echo "error: no pinned MediaMTX for $(uname -s)/$(uname -m)" >&2; exit 1 ;;
esac

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIR="${CARGO_TARGET_DIR:-${ROOT_DIR}/target}/test-tools/mediamtx-${VERSION}"
BIN="${DIR}/mediamtx"
if [[ ! -x "${BIN}" || ! -f "${DIR}/LICENSE" ]]; then
  mkdir -p "${DIR}"
  ARCHIVE="${DIR}/mediamtx.tar.gz"
  curl -fsSL --retry 3 -o "${ARCHIVE}" \
    "${BASE}/${VERSION}/mediamtx_${VERSION}_${PLATFORM}.tar.gz"
  if ! echo "${SHA}  ${ARCHIVE}" | sha256sum -c --status 2>/dev/null &&
    ! echo "${SHA}  ${ARCHIVE}" | shasum -a 256 -c --status 2>/dev/null; then
    rm -f "${ARCHIVE}"
    echo "error: MediaMTX ${VERSION} (${PLATFORM}) does not match its pinned SHA-256" >&2
    exit 1
  fi
  tar -xzf "${ARCHIVE}" -C "${DIR}" mediamtx LICENSE
  rm -f "${ARCHIVE}"
fi
echo "${BIN}"

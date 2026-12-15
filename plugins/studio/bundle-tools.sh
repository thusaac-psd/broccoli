#!/usr/bin/env bash
# Stages studio's native tools for the release bundle into the directory it
# is given: broccoli-feeds and the pinned MediaMTX it runs, with MediaMTX's
# MIT licence, so a relay machine on a closed network needs nothing more.
set -euo pipefail

OUT="$1"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
TARGET="${CARGO_TARGET_DIR:-${ROOT}/target}"

cargo build -p broccoli-feeds --release --locked --manifest-path "${ROOT}/Cargo.toml"
MEDIAMTX="$("${ROOT}/scripts/fetch-mediamtx.sh")"

mkdir -p "${OUT}"
cp "${TARGET}/release/broccoli-feeds" "${OUT}/broccoli-feeds"
cp "${MEDIAMTX}" "${OUT}/mediamtx"
cp "$(dirname "${MEDIAMTX}")/LICENSE" "${OUT}/MEDIAMTX-LICENSE"

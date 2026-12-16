#!/usr/bin/env bash
# Builds a set of the downloadable client binaries for one release platform
# and stages each, with its checksum, in staging/ under its release name.
#
#   scripts/build-client-binaries.sh SET PLATFORM TARGET [EXT]
#
#   SET       downloads  the tools the server image serves at /downloads: the
#                        stress-test tool, and on Linux the studio capture
#                        agent (broccoli-feeds) and the pinned static ffmpeg
#                        it sends feeds with
#             clients    the contestant CLI and the print client
#   PLATFORM  the release's platform name, such as linux-x86_64
#   TARGET    a Rust target triple, or universal2-apple-darwin for one macOS
#             binary of both architectures
#   EXT       the binary's extension, `.exe` on Windows
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "${ROOT_DIR}"

set_name="${1:?usage: $0 SET PLATFORM TARGET [EXT]}"
platform="${2:?usage: $0 SET PLATFORM TARGET [EXT]}"
target="${3:?usage: $0 SET PLATFORM TARGET [EXT]}"
ext="${4:-}"

mkdir -p staging

# build NAME BIN PROFILE TARGET_DIR CARGO_ARGS...: one binary, staged as
# staging/NAME-PLATFORM[EXT]. PROFILE is the profile's directory name.
build() {
  local name="$1" bin="$2" profile="$3" target_dir="$4"
  shift 4
  local built
  if [[ "${target}" == universal2-apple-darwin ]]; then
    local arch
    for arch in x86_64-apple-darwin aarch64-apple-darwin; do
      cargo build "$@" --locked --target "${arch}"
    done
    built="${target_dir}/${target}/${profile}/${bin}"
    mkdir -p "$(dirname "${built}")"
    lipo -create \
      "${target_dir}/x86_64-apple-darwin/${profile}/${bin}" \
      "${target_dir}/aarch64-apple-darwin/${profile}/${bin}" \
      -output "${built}"
  else
    cargo build "$@" --locked --target "${target}"
    built="${target_dir}/${target}/${profile}/${bin}${ext}"
  fi

  stage "${built}" "staging/${name}-${platform}${ext}"
}

# stage FILE DEST: FILE copied to DEST, with its checksum beside it.
stage() {
  local dest="$2"
  cp "$1" "${dest}"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "${dest}" > "${dest}.sha256"
  else
    shasum -a 256 "${dest}" > "${dest}.sha256"
  fi
  echo "staged ${dest}"
}

case "${set_name}" in
  downloads)
    build broccoli-stress-test broccoli-stress-test release target \
      -p stress-test --release
    if [[ "${platform}" == linux-* ]]; then
      build broccoli-feeds broccoli-feeds release target \
        -p broccoli-feeds --release
      ffmpeg="$(scripts/fetch-ffmpeg.sh "${platform}")"
      stage "${ffmpeg}" "staging/broccoli-ffmpeg-${platform}"
      # The build's licence, the full GNU GPL, goes wherever the binary does.
      stage "$(dirname "${ffmpeg}")/LICENSE.txt" "staging/broccoli-ffmpeg-LICENSE.txt"
    fi
    ;;
  clients)
    build broccoli-cli broccoli release-cli target \
      -p broccoli-contestant-cli --profile release-cli
    build broccoli-print-client print-client release plugins/print/client/target \
      --manifest-path plugins/print/client/Cargo.toml --release
    ;;
  *)
    echo "error: unknown set '${set_name}' (downloads or clients)" >&2
    exit 2
    ;;
esac

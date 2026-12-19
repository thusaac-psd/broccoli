#!/usr/bin/env bash
# The plugins' build output (scripts/build-plugins.sh: each WASM module and
# frontend bundle, at the path its manifest names) as one archive, so CI
# builds the plugins once per run and every job that loads them unpacks the
# same files.
#
#   scripts/plugin-assets.sh key            a hash of everything the build reads
#   scripts/plugin-assets.sh pack FILE      archive the build output
#   scripts/plugin-assets.sh unpack FILE    restore it into the checkout
#
# The build output is exactly the git-ignored files under the plugin and
# fixture directories, less dependencies and cargo's own target directories,
# so a new plugin or output path needs no edit here.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "${ROOT_DIR}"

OUTPUT_DIRS=(plugins packages/server/tests)

# Everything a plugin build reads: the plugins and fixture plugins, the SDKs
# they build against, the tool that builds them (with the crates it depends
# on), and the toolchain and lockfiles. A plugin's host-side tests and browser
# checks are not build inputs.
INPUTS=(
  plugins
  packages/server/tests/fixtures
  packages/server/tests/fixtures_results_hold
  packages/server/tests/fixtures_timer_negative
  packages/server-sdk
  packages/broccoli-types
  packages/web-sdk
  packages/dev-cli
  packages/api-types
  packages/cli-core
  Cargo.toml
  Cargo.lock
  rust-toolchain.toml
  package.json
  pnpm-lock.yaml
  pnpm-workspace.yaml
  tsconfig.base.json
  scripts/build-plugins.sh
  scripts/plugin-assets.sh
  ':(exclude,glob)plugins/*/e2e/src/**'
  ':(exclude,glob)plugins/*/e2e/tests/**'
  ':(exclude,glob)plugins/*/frontend/e2e/**'
  ':(exclude)plugins/e2e-support'
)

outputs() {
  git ls-files --others --ignored --exclude-standard -z -- "${OUTPUT_DIRS[@]}" |
    grep -zvE '(^|/)(node_modules|target)/'
}

case "${1:-}" in
  key)
    # Paths, modes and blob ids of the tracked inputs.
    git ls-files -s -- "${INPUTS[@]}" | sha256sum | cut -d' ' -f1
    ;;
  pack)
    file="${2:?pack needs a file}"
    list="$(mktemp)"
    trap 'rm -f "${list}"' EXIT
    # grep exits 1 when nothing is left, which the size check below reports.
    outputs > "${list}" || true
    if [[ ! -s "${list}" ]]; then
      echo "error: no plugin build output; run scripts/build-plugins.sh first" >&2
      exit 1
    fi
    tar --null -T "${list}" -czf "${file}"
    ;;
  unpack)
    file="${2:?unpack needs a file}"
    tar -xzf "${file}"
    ;;
  *)
    echo "usage: $0 key | pack FILE | unpack FILE" >&2
    exit 2
    ;;
esac

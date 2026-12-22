#!/usr/bin/env bash
# The plugins' build output (scripts/build-plugins.sh: each WASM module and
# frontend bundle, at the path its manifest names) as one archive, so CI
# builds the plugins once per run and every job that loads them unpacks the
# same files.
#
#   scripts/plugin-assets.sh key            a hash of everything the build reads
#   scripts/plugin-assets.sh pack FILE      archive the build output
#   scripts/plugin-assets.sh unpack FILE    restore it into the checkout
#   scripts/plugin-assets.sh reuse FILE     restore from an earlier build's
#       archive the plugins nothing has changed for, and print the directories
#       of the others, which are left to build
#
# The archive names, for each directory scripts/build-plugins.sh builds, a hash
# of what that build read: the directory itself and what every plugin build
# reads. A plugin that reads another's files would need them in its hash; none
# does.
#
# The build output is exactly the git-ignored files under the plugin and
# fixture directories, less dependencies and cargo's own target directories,
# so a new plugin or output path needs no edit here.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "${ROOT_DIR}"

OUTPUT_DIRS=(plugins packages/server/tests)

# What every plugin build reads beside its own directory: the SDKs they build
# against, the tool that builds them (with the crates it depends on), and the
# toolchain and lockfiles.
SHARED=(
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
)

# A plugin's host-side tests and browser checks are not build inputs.
NOT_INPUTS=(
  ':(exclude,glob)plugins/*/e2e/src/**'
  ':(exclude,glob)plugins/*/e2e/tests/**'
  ':(exclude,glob)plugins/*/frontend/e2e/**'
  ':(exclude)plugins/e2e-support'
)

# Where the archive holds [`keys`] of its build.
KEYS=target/plugin-assets.keys

# A line for each directory that is built: a hash of the paths, modes and blob
# ids of the tracked files its build reads, and the directory.
keys() {
  local dir shared files
  shared="$(git ls-files -s -- "${SHARED[@]}" | sha256sum)"
  # Listed once for every directory: given one directory and an exclusion that
  # lies outside it, git ls-files can list nothing.
  files="$(git ls-files -s -- "${OUTPUT_DIRS[@]}" "${NOT_INPUTS[@]}")"
  ./scripts/build-plugins.sh --list | while IFS= read -r dir; do
    printf '%s %s\n' "$({
      echo "${shared}"
      # A tab comes before the path.
      grep -F $'\t'"${dir}/" <<< "${files}"
    } | sha256sum | cut -d' ' -f1)" "${dir}"
  done
}

outputs() {
  git ls-files --others --ignored --exclude-standard -z -- "${OUTPUT_DIRS[@]}" |
    grep -zvE '(^|/)(node_modules|target)/'
}

case "${1:-}" in
  key)
    keys | sha256sum | cut -d' ' -f1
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
    mkdir -p "$(dirname "${KEYS}")"
    keys > "${KEYS}"
    printf '%s\0' "${KEYS}" >> "${list}"
    tar --null -T "${list}" -czf "${file}"
    ;;
  unpack)
    file="${2:?unpack needs a file}"
    tar -xzf "${file}"
    ;;
  reuse)
    file="${2:?reuse needs a file}"
    earlier="$(mktemp -d)"
    trap 'rm -rf "${earlier}"' EXIT
    tar -xzf "${file}" -C "${earlier}"
    keys | while IFS= read -r line; do
      dir="${line#* }"
      # An archive with no keys matches nothing (-s), and so every plugin is
      # built.
      if grep -Fxqs -- "${line}" "${earlier}/${KEYS}"; then
        # A plugin whose build writes no file has no directory in the archive.
        [[ ! -d "${earlier}/${dir}" ]] || cp -a "${earlier}/${dir}/." "${dir}/"
      else
        echo "${dir}"
      fi
    done
    ;;
  *)
    echo "usage: $0 key | pack FILE | unpack FILE | reuse FILE" >&2
    exit 2
    ;;
esac

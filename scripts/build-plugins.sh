#!/usr/bin/env bash
# Builds every plugin in `plugins/*` that has buildable server or web assets in
# plugin.toml, and every test fixture plugin (a plugin.toml next to a
# Cargo.toml under packages/server/tests, or under a plugin's own test crate,
# `plugins/<plugin>/e2e`). The CLI copies produced WASM modules
# to manifest entry paths and builds plugin frontend bundles into their
# manifest web roots. Plugin frontends are pnpm workspace members, so one root
# install covers them all.
#
# The WASM modules are build output and git-ignored, so the server's tests
# always load plugins and fixtures built from the current SDK sources.
#
# Every plugin crate builds into the one target directory `target/plugins`, so
# a cache of `target/` (CI's rust-cache) covers plugin builds too.
#
# `build-plugins.sh --list` prints the directories it builds, relative to the
# repository, and `build-plugins.sh DIR...` builds just those named.
#
# `PLUGIN_BUILD_JOBS` (1) builds that many plugins at once. Cargo locks a
# target directory for a whole build and each module is optimized on one core,
# so each job builds in a copy of the target directory, and one copy is kept
# for the next build. The jobs need GNU cp and xargs and the disk for the
# copies, so a build uses them only when asked, as CI does.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
PLUGINS_DIR="${ROOT_DIR}/plugins"
FIXTURES_DIR="${ROOT_DIR}/packages/server/tests"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${ROOT_DIR}/target/plugins}"

if [[ ! -d "${PLUGINS_DIR}" ]]; then
  echo "no plugins directory at ${PLUGINS_DIR}" >&2
  exit 1
fi

JOBS="${PLUGIN_BUILD_JOBS:-1}"
if ! [[ "${JOBS}" =~ ^[1-9][0-9]*$ ]]; then
  echo "error: PLUGIN_BUILD_JOBS is '${JOBS}', not a number of jobs" >&2
  exit 1
fi

shopt -s nullglob
plugins=()
for plugin_dir in "${PLUGINS_DIR}"/*/; do
  manifest="${plugin_dir}plugin.toml"
  if [[ -f "${manifest}" ]] && grep -Eq '^\[(server|web)\][[:space:]]*$' "${manifest}"; then
    plugins+=("${plugin_dir%/}")
  fi
done

while IFS= read -r -d '' manifest; do
  fixture_dir="$(dirname "${manifest}")"
  if [[ -f "${fixture_dir}/Cargo.toml" ]]; then
    plugins+=("${fixture_dir}")
  fi
done < <(find "${FIXTURES_DIR}" "${PLUGINS_DIR}"/*/e2e -name target -prune -o -name plugin.toml -print0 | sort -z)

if [[ "${1:-}" == "--list" ]]; then
  for dir in "${plugins[@]}"; do
    echo "${dir#"${ROOT_DIR}/"}"
  done
  exit 0
elif [[ $# -gt 0 ]]; then
  named=()
  for name in "$@"; do
    dir="${ROOT_DIR}/${name%/}"
    if [[ " ${plugins[*]} " != *" ${dir} "* ]]; then
      echo "error: ${name} is not a plugin this builds; see --list" >&2
      exit 1
    fi
    named+=("${dir}")
  done
  plugins=("${named[@]}")
fi

if [[ ${#plugins[@]} -eq 0 ]]; then
  echo "warning: no plugins with [server] or [web] entries were built" >&2
  exit 0
fi

has_web=0
for dir in "${plugins[@]}"; do
  if grep -Eq '^\[web\][[:space:]]*$' "${dir}/plugin.toml"; then
    has_web=1
    break
  fi
done

if [[ ${has_web} -eq 1 ]]; then
  echo "==> Building shared web SDK"
  (
    cd "${ROOT_DIR}"
    pnpm install --frozen-lockfile
    pnpm --filter @broccoli/web-sdk build
  )
fi

# The build tool, built once: `cargo run` per plugin would check the whole
# workspace's freshness again for each.
echo "==> Building broccoli-dev"
(cd "${ROOT_DIR}" && cargo build -p broccoli-dev-cli --locked)
BROCCOLI_DEV="${CARGO_TARGET_DIR}/debug/broccoli-dev"

cd "${ROOT_DIR}"
if [[ "${JOBS}" -eq 1 ]]; then
  for dir in "${plugins[@]}"; do
    echo "==> Building plugin: ${dir#"${ROOT_DIR}/"}"
    "${BROCCOLI_DEV}" plugin build "${dir}" --release
  done
  exit 0
fi

# What a plugin build reads and writes; the rest of the target directory is
# the build tool's own.
PARTS=(release wasm32-wasip1)
copies="$(mktemp -d "${CARGO_TARGET_DIR}/jobs.XXXXXX")"
trap 'rm -rf "${copies}"' EXIT
for ((job = 0; job < JOBS; job++)); do
  mkdir "${copies}/${job}"
  for part in "${PARTS[@]}"; do
    if [[ -d "${CARGO_TARGET_DIR}/${part}" ]]; then
      cp -a "${CARGO_TARGET_DIR}/${part}" "${copies}/${job}/"
    fi
  done
done

# Each plugin's output is printed whole once it is built, so the jobs' lines
# do not mix. A failed build fails xargs, and with it the script.
export ROOT_DIR BROCCOLI_DEV copies
# shellcheck disable=SC2016 # expanded by each job's own shell
printf '%s\0' "${plugins[@]}" |
  xargs -0 -n 1 -P "${JOBS}" --process-slot-var=JOB bash -c '
    status=0
    started=${SECONDS}
    log="$(CARGO_TARGET_DIR="${copies}/${JOB}" "${BROCCOLI_DEV}" plugin build "$1" --release 2>&1)" || status=$?
    printf "==> Building plugin: %s\n%s\n    (%ss)\n" "${1#"${ROOT_DIR}/"}" "${log}" "$((SECONDS - started))"
    exit "${status}"
  ' build

# One job's copy, the one that compiled the most, is kept whole for the next
# build. Copies are never merged: a crate whose build script writes code
# compiles to other metadata in each directory under the same file name, so a
# merge pairs a crate with a dependency it was not compiled against, which
# Cargo calls fresh and rustc cannot load.
kept="$(du -s "${copies}"/* | sort -rn | head -n 1 | cut -f 2)"
for part in "${PARTS[@]}"; do
  if [[ -d "${kept}/${part}" ]]; then
    rm -rf "${CARGO_TARGET_DIR:?}/${part}"
    mv "${kept}/${part}" "${CARGO_TARGET_DIR}/"
  fi
done

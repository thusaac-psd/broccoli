#!/usr/bin/env bash
# Lists the plugins' end-to-end test crates: the root workspace members under
# `plugins/<plugin>/e2e`, read from `cargo metadata`, so a new plugin's crate is
# listed without editing anything. CI runs each in a job of its own and the
# Rust job's workspace test excludes them, both from this one list, so no crate
# is left out of either.
#
#   scripts/plugin-e2e-crates.sh            one package name per line
#   scripts/plugin-e2e-crates.sh --json     a JSON array, for a CI matrix
#   scripts/plugin-e2e-crates.sh --exclude  `--exclude <name>` arguments
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "${ROOT_DIR}"

names="$(cargo metadata --no-deps --format-version 1 --locked |
  jq -r --arg root "${ROOT_DIR}/plugins/" '
    .packages[]
    | select(.manifest_path | startswith($root) and endswith("/e2e/Cargo.toml"))
    | .name' | sort)"

if [[ -z "${names}" ]]; then
  echo "error: no plugins/*/e2e crates in the workspace" >&2
  exit 1
fi

case "${1:-}" in
  --json) jq -cnR '[inputs]' <<<"${names}" ;;
  --exclude) sed 's/^/--exclude /' <<<"${names}" | tr '\n' ' ' ;;
  "") echo "${names}" ;;
  *) echo "usage: $0 [--json|--exclude]" >&2; exit 2 ;;
esac

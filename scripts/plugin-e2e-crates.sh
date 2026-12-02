#!/usr/bin/env bash
# Lists the plugins' end-to-end test crates: the root workspace members under
# `plugins/<plugin>/e2e` and `plugins/e2e-support`, whose tests run the
# shipped plugins together, read from `cargo metadata`, so a new plugin's crate is
# listed without editing anything. CI's plugin e2e shards run them and the
# Rust job's workspace test excludes them, both from this one list, so no crate
# is left out of either.
#
#   scripts/plugin-e2e-crates.sh            one package name per line
#   scripts/plugin-e2e-crates.sh --json     a JSON array, for a CI matrix
#   scripts/plugin-e2e-crates.sh --exclude  `--exclude <name>` arguments
#   scripts/plugin-e2e-crates.sh --shards N
#       a JSON array of N CI shards, `{"shard": "i/N", "packages": "-p a -p b"}`,
#       the crates dealt round-robin in name order, so every crate is in
#       exactly one shard and a new crate needs no workflow edit
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "${ROOT_DIR}"

names="$(cargo metadata --no-deps --format-version 1 --locked |
  jq -r --arg root "${ROOT_DIR}/plugins/" '
    .packages[]
    | select(.manifest_path | startswith($root)
        and (endswith("/e2e/Cargo.toml") or endswith("/e2e-support/Cargo.toml")))
    | .name' | sort)"

if [[ -z "${names}" ]]; then
  echo "error: no plugins/*/e2e crates in the workspace" >&2
  exit 1
fi

case "${1:-}" in
  --json) jq -cnR '[inputs]' <<<"${names}" ;;
  --exclude) sed 's/^/--exclude /' <<<"${names}" | tr '\n' ' ' ;;
  --shards)
    shards="${2:?--shards needs a count}"
    jq -cnR --argjson n "${shards}" '
      [inputs] as $names
      | [range(0; $n) as $i
         | {shard: "\($i + 1)/\($n)",
            packages: ([$names | to_entries[] | select(.key % $n == $i) | "-p \(.value)"] | join(" "))}
         | select(.packages != "")]' <<<"${names}"
    ;;
  "") echo "${names}" ;;
  *) echo "usage: $0 [--json|--exclude|--shards N]" >&2; exit 2 ;;
esac

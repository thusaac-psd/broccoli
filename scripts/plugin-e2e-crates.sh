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
#       a JSON array of CI shards, `{"shard": "i/M", "packages": "-p a -p b"}`:
#       each crate in SOLO in a shard of its own, then the rest dealt
#       round-robin in name order into N shards, so every crate is in exactly
#       one shard and a new crate needs no workflow edit
set -euo pipefail

# Crates whose tests alone take about as long as a shard of the others, so
# each runs in a shard of its own and no shard waits on a second one: the
# contest-day scenarios take about 6 minutes and the communication problems'
# corpus about 6, the rest together about 12.
SOLO=(plugin-e2e-support communication-evaluator-e2e)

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
    jq -cnR --argjson n "${shards}" --argjson solo "$(jq -cn '$ARGS.positional' --args "${SOLO[@]}")" '
      [inputs] as $names
      | ([$names[] | select(. as $c | $solo | index($c))] | map("-p \(.)")) as $alone
      | [$names[] | select(. as $c | $solo | index($c) | not)] as $rest
      | ($alone
         + [range(0; $n) as $i
            | [$rest | to_entries[] | select(.key % $n == $i) | "-p \(.value)"] | join(" ")])
      | map(select(. != ""))
      | length as $m
      | to_entries
      | map({shard: "\(.key + 1)/\($m)", packages: .value})' <<<"${names}"
    ;;
  "") echo "${names}" ;;
  *) echo "usage: $0 [--json|--exclude|--shards N]" >&2; exit 2 ;;
esac

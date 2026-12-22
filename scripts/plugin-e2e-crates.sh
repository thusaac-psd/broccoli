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
#       a JSON array of CI shards, `{"shard": "i/M", "packages": "-p a -p b",
#       "filter": ".."}`: each crate in SOLO in a shard of its own, each in
#       HALVES in two, then the rest dealt round-robin in name order into N
#       shards. Every test is in exactly one shard, and a new crate needs no
#       workflow edit. `filter` is for the test binary: empty but in the two
#       shards of a halved crate, where one runs what matches its filter and
#       the other skips just that, so a new test is always in one of them
set -euo pipefail

# Crates whose tests alone take about as long as a shard of the others, so
# each runs in a shard of its own and no shard waits on a second one: the
# communication problems' corpus takes about 6 minutes, the crates in no list
# here together about 12.
SOLO=(communication-evaluator-e2e)

# Crates whose tests take longer than that, as `crate:filter`: the contest
# day's second cut, and the studio tests that stream real media.
HALVES=(plugin-e2e-support:second_cut studio-e2e:media)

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
    jq -cnR --argjson n "${shards}" \
      --argjson solo "$(jq -cn '$ARGS.positional' --args "${SOLO[@]}")" \
      --argjson halves "$(jq -cn '$ARGS.positional | map(split(":") | {crate: .[0], filter: .[1]})' \
        --args "${HALVES[@]}")" '
      [inputs] as $names
      | ($solo + ($halves | map(.crate))) as $apart
      | ($apart - $names) as $gone
      | if $gone != [] then error("no such e2e crate: \($gone | join(", "))") else . end
      | ($names - $apart) as $rest
      | (($solo | map({packages: "-p \(.)", filter: ""}))
         + ($halves | map({packages: "-p \(.crate)", filter: ("--skip " + .filter, .filter)}))
         + [range(0; $n) as $i
            | [$rest | to_entries[] | select(.key % $n == $i) | "-p \(.value)"] | join(" ")
            | select(. != "")
            | {packages: ., filter: ""}])
      | length as $m
      | to_entries
      | map({shard: "\(.key + 1)/\($m)"} + .value)' <<<"${names}"
    ;;
  "") echo "${names}" ;;
  *) echo "usage: $0 [--json|--exclude|--shards N]" >&2; exit 2 ;;
esac

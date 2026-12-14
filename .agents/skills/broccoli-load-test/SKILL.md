---
name: broccoli-load-test
description:
  Use to load-test a running Broccoli server with the stress-test tool, after a
  change to judging, the queue, the database paths or anything a contest's peak
  load touches, and to read its verdict.
---

# Load-test a running server

`packages/stress-test` builds `broccoli-stress-test`, which drives a server over
HTTP only. It needs a running stack with at least one worker
(`broccoli-run-stack`), `batch-evaluator` and a contest plugin loaded, and an
admin account.

A worker on the mock sandbox (`BROCCOLI__WORKER__SANDBOX_BACKEND=mock`) enforces
no memory limit, so the correctness phase's memory-limit scenario fails there by
design: judge correctness and load on isolate (`broccoli-isolate-suites` builds
a container that has it); the mock checks wiring only.

## Run it

```bash
cargo build --release -p stress-test
target/release/broccoli-stress-test \
  --url http://127.0.0.1:3000 \
  --admin-username admin --admin-password admin-password-123 \
  --json > /tmp/stress.json; echo "exit=$?"
```

- `--skip-load` runs only the correctness phase (nine judged scenarios, about 30
  seconds): the smoke test after any judging change.
- `--total 500 --rate 30 --concurrency 100 --p95-budget-ms 20000` shapes the
  load phase; `--seed` makes the mix repeatable.
- `--contest-id <id>` adds a burst against a real contest, checking that every
  submission finishes and judges the same way twice.

## Read the result

The exit code is the verdict: `0` pass, `1` correctness failed, `2` load failed
(p95 over budget or errors), `3` the contest burst failed, `4` setup failed, `5`
passed with cleanup warnings, `64` bad arguments. With `--json`, read
`load.p95_ms`, `load.error_count` and `correctness.failed_scenarios`:

```bash
jq '{result, correctness: .correctness.failed_scenarios, p95: .load.p95_ms, errors: .load.error_count}' /tmp/stress.json
```

A load result is only comparable with another taken on the same machine with the
same worker count; say both when you report one. Worker concurrency stays 1
(`worker.max_concurrency`), so throughput scales by adding workers, never by
raising it.

## Comparing two builds

To show whether a change makes things faster or slower, A/B it:

- one machine, the same worker count and the same seed for both runs;
- a fresh stack for each run (`docker compose down -v`), so neither inherits the
  other's data or caches;
- `master` as the baseline, run the same way just before or after the change;
- with `pg_stat_statements` on, to say which queries moved, not only that p95
  did.

Repeat each side at least twice; a difference smaller than the spread between
repeats is no difference.

Never point the stress test at a deployment contestants are using: its
submissions queue ahead of theirs.

## Its own tests

```bash
cargo test -p stress-test            # unit and harness tests
just stress-test-portability          # the static musl binaries (Linux, needs `cross`)
```

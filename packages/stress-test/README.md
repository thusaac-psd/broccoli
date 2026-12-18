# broccoli-stress-test

A single static binary that contest/IT admins run on a freshly provisioned
contest box to verify the Broccoli platform is wired up correctly **and** can
sustain expected contest load. Answers one question with high confidence: **is
this hardware safe to run a contest on right now?**

The tool drives a running Broccoli server purely over HTTP. It needs no DB or
Redis access, no Rust toolchain, no privileged credentials beyond a pre-existing
admin user.

## For admins

### Prerequisites

- A Broccoli server reachable over HTTP and ready to accept submissions.
- An **admin user already provisioned** in that server. The stress test cannot
  create one. Registration on Broccoli always assigns the `contestant` role
  only. If you don't have an admin yet, seed one via the DB or whatever
  provisioning tool your deployment uses.
- Plugins on the server that provide the scenario's contest type, problem type,
  languages and checker formats. The stress test reads the server's registries
  (`GET /api/v1/plugins/registries`): the contest type is `--contest-type`, else
  the scenario's `contest_type`, else the first contest type (by name) that
  judges practice; the problem type is `--problem-type`, else the scenario's
  `problem_type`, else the server's only one. A type the server lacks fails the
  run fast, naming what it has.

### Running

```sh
broccoli-stress-test \
    --url https://judge.example.com \
    --admin-username admin \
    --admin-password '<password>'
```

Read the final summary block. A pass prints a green
`✓ System is ready for contest.` A fail prints a red `✗ DO NOT RUN CONTEST`
followed by the issues that block it.

### Output modes

Three renderers, picked automatically:

| Condition                                          | Renderer                                                                                                   |
| -------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `--json`                                           | suppresses human output; emits a single JSON object at the end                                             |
| stdout is a TTY ≥ 80×24                            | live TUI dashboard (phases, throughput sparkline, latency bars, verdict chart, in-flight gauge, event log) |
| stdout is piped, redirected, or smaller than 80×24 | plain-text event stream, one structured line per event                                                     |

The TUI auto-detects color (`COLORTERM=truecolor` → 24-bit, `TERM=*-256color` →
256, `NO_COLOR` → none) and Unicode (`LANG`/`LC_CTYPE` containing `UTF-8` →
box-drawing glyphs, otherwise an ASCII fallback table).

TUI key bindings: `q` / `Esc` / `Ctrl-C` quit, `p` toggle event log pause, `↑` /
`↓` scroll the event log. The final summary block always prints to plain stdout
after the TUI exits, so it survives in scrollback.

### Quick post-deploy sanity (~30s)

```sh
broccoli-stress-test --url ... --admin-username ... --admin-password ... \
    --skip-load
```

Just runs the 9-scenario correctness phase. Cheap; useful immediately after a
deploy to confirm nothing's smoke-broken.

### Tuning the load phase

```sh
broccoli-stress-test --url ... --admin-username ... --admin-password ... \
    --total 500 --rate 30 --concurrency 100 --p95-budget-ms 20000
```

| Flag                | Default | Purpose                                               |
| ------------------- | ------- | ----------------------------------------------------- |
| `--total`           | 200     | How many submissions to fire in the load phase.       |
| `--rate`            | 20      | Target submissions per second (token-bucket).         |
| `--concurrency`     | 50      | Maximum in-flight submissions.                        |
| `--per-job-timeout` | 60      | Per-submission timeout in seconds.                    |
| `--p95-budget-ms`   | 15000   | p95 latency ceiling. Exceeding this fails the run.    |
| `--seed`            | 0       | RNG seed for the load mix. Same seed → same sequence. |

### Targeting your real contest plugin

```sh
broccoli-stress-test --url ... --admin-username ... --admin-password ... \
    --contest-id 42 --contest-concurrency 20
```

After the self-contained correctness + load phases pass, this fires a small
concurrent burst against your actual contest. Asserts liveness (every submission
reaches a terminal status within `--per-job-timeout`) and determinism (every
submission produces the same final verdict) rather than verdict correctness,
because we don't know your problem's right answer.

The phase auto-skips with a clear reason in any of:

- The scenario declares no `[echo]` program (the built-in one does).
- The contest has zero problems.
- The selected problem has no sample test cases.
- The selected problem's checker format is not one the scenario's `[echo]` lists
  (a checker that does more than compare the output cannot be matched by
  printing the sample answer).

Skipping is **not** a failure. Pass `--problem-id <id>` to target a specific
problem within the contest; otherwise the lowest-position problem is chosen.

### Replaying a past contest

`replay` plays a past contest again through the whole chain, judging, boards,
live updates and broadcast overlays, 1 to 20 times faster: a rehearsal of the
broadcast on real data.

```sh
broccoli-stress-test replay --url ... --admin-username ... --admin-password ... \
    --contest 12 --speed 20 --start-in 120
```

It creates a private contest of the same type, with the same problems and the
contest and contest-problem configs that were set, enrolls one new user per
participant under that participant's display name, and prints the new contest's
id. Open the overlays on it before `--start-in` runs out. From the start, every
submission the participants made goes in again from its new user, with the same
files and language, at its contest time divided by `--speed`; the contest lasts
the past one's length divided by `--speed`.

- A config that counts contest time is copied as it is, so at 20× a one-hour
  freeze covers the whole replay, and a cooldown or a submission limit refuses
  submissions the past contest took, each counted as an error. Give the scaled
  value with `--config <plugin>/<namespace>=<JSON>`, which replaces that contest
  config whole and may be given more than once.
- Penalty totals shrink with the contest: a submission at minute 200 counts at
  minute 10 at 20×.
- The replay publishes no results whatever the past contest did: the overlays
  read it with a broadcast key.
- A config that holds a secret, or one this server cannot read, is not copied;
  the summary lists it to set by hand.
- Pauses are not replayed: a submission's contest time is its distance from the
  past contest's start.
- A contest the replay cannot finish setting up (a refused `--config`) is
  deleted again.

#### From a contest export

`--export <dir>` plays a contest export instead, such as a pseudonymised one
(`broccoli-contest-data-export`): a directory with `manifest.tsv`, one row per
submission with its `submission`, `team`, `problem`, `minute` and `verdict`.

```sh
broccoli-stress-test replay --url ... --admin-username ... --admin-password ... \
    --export ./contest5 --contest-type icpc --problem-type batch --minutes 300 \
    --top 213 --speed 4 --config 'icpc/contest={"freeze_minutes":15,"penalty_minutes":5}'
```

- It enrolls one user per team under the team's name in the export, and makes
  one stand-in problem per problem label. `--top N` plays only the N teams that
  finished highest (most solved, then least penalty time), with all their
  submissions.
- Each submission goes in as a stand-in program, not its source. The program
  waits as long as the contest took to judge it (log-normal, median 1.8 s, 90%
  under 4.7 s; from minute 240, the archive's freeze hour, median 2.6 s, 90%
  under 6.4 s; the same for the same row on every run, at most 10 s, divided by
  `--speed`), then reaches the verdict the export records. The whole chain
  judges it on any worker: queue, sandbox, evaluator and board.
- A time limit stand-in reaches its verdict at the wall limit, three times the
  stand-in problems' time limit: about 18 contest seconds late at 4×. A memory
  limit stand-in is a memory limit on isolate and a runtime error on the mock
  sandbox, which enforces no memory limit; the summary counts it as a changed
  verdict.
- A submission the export marks `Pending` was never judged and is left out; the
  run says how many.
- The stand-ins run as `python3`, so a worker needs the interpreter.

A replay stays after the run, for the resolver and a second look. Remove it, its
contest, the users the replay made for it and an export's stand-in problems,
with the command the summary prints:

```sh
broccoli-stress-test replay --url ... --admin-username ... --admin-password ... --remove 41
```

It removes only a contest a replay made, and only the users that replay named,
read from the first line of the contest's description.

The summary gives how late submissions went out against their schedule, the time
from each submission to its verdict, and how many verdicts differ from the past
ones. It exits `0` when every submission was made and judged, `1` otherwise, and
`2` when it could not set the replay up.

### Exit codes

| Code | Meaning                                              |
| ---- | ---------------------------------------------------- |
| `0`  | PASS. System is ready for contest.                   |
| `1`  | Correctness phase failed.                            |
| `2`  | Load phase failed.                                   |
| `3`  | Pass-through phase failed (liveness or determinism). |
| `4`  | Bootstrap or setup error (couldn't even start).      |
| `5`  | Otherwise-passing run had cleanup warnings.          |
| `64` | Bad CLI arguments.                                   |

### What the test creates and tears down

The stress test creates the scenario's problems, titled
`stress-test:<problem-id>`, with their test cases. After every run it deletes
them unconditionally (best-effort). Failures here surface as warnings and exit
code `5` rather than `0`, but never flip a passing run to FAIL.

To inspect what's left after a run, pass `--keep-fixtures`. The summary will
then list the resource ids.

### CI integration

`--json` suppresses the human-readable plain-text renderer and emits a single
JSON object on stdout once the run finishes. The schema is versioned via the
top-level `schema_version` field (currently `1`) so consumers can pin against a
known shape.

```json
{
  "schema_version": 1,
  "result": "pass",
  "exit_code": 0,
  "target_url": "http://localhost:3000",
  "duration_seconds": 21.7,
  "bootstrap": { "ok": true, "error": null },
  "correctness": { "total": 9, "passed": 9, "failed_scenarios": [] },
  "load": {
    "total": 200,
    "completed": 200,
    "passed": 200,
    "p50_ms": 820,
    "p95_ms": 2104,
    "p99_ms": 3401,
    "max_ms": 4012,
    "p95_budget_ms": 15000,
    "passed_budget": true,
    "error_count": 0,
    "passed_overall": true
  },
  "passthrough": {
    "state": "not_run",
    "reason": null,
    "ok": null,
    "count": null
  },
  "cleanup": { "warnings": [] }
}
```

`correctness` and `load` are `null` when the corresponding `--skip-*` flag was
set. `passthrough.state` is one of `not_run` (no `--contest-id`), `skipped`
(opted in but auto-skipped, e.g. an unlisted checker format), or `completed`.
The `exit_code` field always matches the process exit status.

The tool uses stderr for `tracing` log lines (filter via `RUST_LOG`); the JSON
payload goes to stdout. Pipe-safe.

### Caveats

Don't use `--admin-token` for anything longer than a couple of minutes (might
expire before the run completes). Use `--admin-username` and `--admin-password`
for these runs.

## For developers

### Scenarios

A run's workload is a scenario: a directory holding a `scenario.toml` and the
files it names, every path relative to that directory.
[`scenarios/ab`](scenarios/ab/scenario.toml) is the built-in A+B scenario,
embedded in the binary by `build.rs`; `--scenario <dir>` (and
`perf --scenario-dir <dir>`) runs another one, such as
[`plugins/e2e-support/scenarios/contest-day`](../../plugins/e2e-support/scenarios/contest-day/scenario.toml),
a whole contest day. Adding a problem, a solution or a contest is a data change:
the code names no contest type, problem type, language, checker format or
plugin.

```toml
seed = 1                      # the workload's mix, unless --seed
problem_type = "batch"        # unless a problem or --problem-type says
contest_type = "icpc"         # the default profiles' contest type, unless --contest-type

[defaults]                    # what a problem leaves out
time_limit_ms = 2000
memory_limit_kb = 262144
checker_format = "exact"

[scoreboards]                 # the route the mixed profile polls, by contest type
icpc = "/api/v1/p/icpc/api/plugins/icpc/contests/{contest_id}/standings"

[[problem]]
id = "sum"
title = "Sum"
problem_type = "batch"        # optional, as are the [defaults] fields
# Its tests, one of:
test = [{ input = "1 2\n", output = "3\n" }]                # inline
tests = "sum/tests"           # a directory of <name>.in and <name>.ans (or .out) pairs
generate = { count = 70, input = ["python3", "sum/gen.py", "{index}"], answer = ["python3", "sum/answer.py"] }
# Files uploaded as config blobs before the configs are written.
upload = [{ name = "manager", path = "sum/manager.cpp" }]
# Files linked into a language's programs.
additional_file = [{ language = "cpp", name = "grader.cpp", path = "sum/grader.cpp" }]
submission_format = { cpp = ["solution.cpp"] }               # optional

[[problem.config]]            # a plugin config at the problem's scope
plugin = "communication-evaluator"
namespace = "communication"
value = { manager_sources = ["{{upload.manager}}"] }

[[problem.solution]]
id = "sum-ac"
language = "cpp"
files = [{ name = "solution.cpp", path = "sum/ac.cpp" }]
expected_status = "Judged"
expected_verdict = "Accepted"
weight = 25                   # its share of the mix; 0 judges it only for correctness

[[problem]]                   # a problem directory: the problem its problem.toml
from = "../shared/sort"       # declares, with [[solution]] and [[config]] tables
                              # and its paths relative to that directory

[[contest]]                   # for the workload command
id = "day"
contest_type = "ioi"
problems = ["sum"]
contestants = 5000
weight = 1                    # its share of the arrivals

[[contest.config]]            # a plugin config at the contest's scope, or with
plugin = "ioi"                # `problem`, at that contest problem's
namespace = "task"
problem = "sum"
value = { subtasks = [{ name = "All", scoring_method = "group_min", max_score = 100.0, test_cases = ["1", "2"] }] }

[arrivals]                    # submissions per modeled second, piecewise
phase = [{ until_s = 1800, rate = 3.0 }, { until_s = 18000, rate = 1.2 }]

[clarifications]              # each contest's Q&A, posted before the arrivals
questions = 300               # each from a different contestant
answered_publicly = 0.3       # for every contestant
answered_privately = 0.55     # to the asker alone; the rest stay unanswered
announcements = 15

[[page]]                      # a contest page the contestants keep open
id = "scoreboard"
weight = 25                   # its share of the contestants
poll = [                      # what it reads, every_ms apart, each seat's pace
  { read = "contest", every_ms = 60000, spread = 0.25 },  # drawn a quarter either way
  { read = "clarifications", every_ms = 30000 },
  { read = "scoreboard", every_ms = 30000, spread = 0.25 }, # the [scoreboards] route
]

[echo]                        # what --contest-id submits: prints a sample answer
language = "python3"
file = { name = "main.py", path = "echo.py" }  # its source holds {{output_hex}}
checker_formats = ["exact", "tokens"]          # the formats a printed answer passes
```

A problem directory's `problem.toml` holds one problem's fields at its top level
(`id`, `tests`, `generate`, `upload`, `[[config]]`, `[[solution]]` and the
rest), so scenarios share a problem by naming its directory. A generated test's
input is the standard output of `input`, run in the directory of the file that
declares the problem with `{index}` the test's index from 1; its expected output
is that of `answer` given the input, or empty without one. A test is labeled by
its file's stem in a directory and by its index otherwise, so a subtask names
tests by those labels. In a config value, `"{{upload.NAME}}"` becomes the
uploaded file's `{ filename, hash }` and `"{{upload.NAME.hash}}"` its hash.

The default profiles create the problems, judge every solution once
(correctness) and submit them in proportion to their weights (load).

### A contest day

`workload` runs a scenario's contests: it creates its problems, uploads and
configs, creates each contest with its problems and configs, enrolls its
contestants (contestant `i` is one user in every contest that enrolls more than
`i`), and replays `[arrivals]` as contest submissions, each a seeded pick of
contest, contestant, problem and solution, checking every verdict. It exits `0`
when every submission got its expected verdict and `1` otherwise.

```sh
broccoli-stress-test workload --url ... --admin-username ... --admin-password ... \
    --scenario plugins/e2e-support/scenarios/contest-day --time-scale 0.1
```

With `[clarifications]`, each contest first gets its questions, from distinct
contestants, the admin's public and private answers, and its announcements. With
`[[page]]`, every contestant of the pool signs in before the replay and keeps
one page of a contest it is enrolled in open until the replay ends: a page drawn
by weight, polling each of its reads at a pace drawn within its spread, in real
seconds whatever `--time-scale`, as a browser polls, and asking for a tagged
answer again with its `ETag`. The access token is renewed with the refresh
cookie at nine tenths of the lifetime the server gave it, as the browser renews
it, so no read meets an expired token and the run's sign-ins happen once. The
summary gives each read's count, rate, errors, mean answer size and latency, and
a failed read fails the run.

Every client of the run answers the server's back-pressure as the web app does:
a request answered busy (503) is sent again after its `Retry-After`, up to six
times, and a submission whose outcome is withheld because a plugin cannot decide
on it right now is polled on. The summary counts both, next to the throughput,
the verdict latency and how late submissions went out, over the run and per
phase of `[arrivals]`, and the `SystemError` verdicts among the mismatches.

`--live-streams` has every viewer also hold its tab's live event stream, joined
to its contest (`GET /api/v1/events?contests={id}`), open through the replay; an
admin turns live updates on first. A stream opens and reopens as the web app's
live connection does: after a failure it waits two seconds, doubling up to
thirty, jittered, and at least a 503's `Retry-After` stretched by up to twice
it; after `reauth` it renews its token and reopens within two seconds, with the
`Last-Event-ID` it last heard; a stream silent for 45 seconds counts as dropped;
after `off` it asks again in ten minutes; a token refused again after its
renewal backs off like any failure. `--announce-every <SECS>` posts an
announcement to every contest at that pace through the replay, registering each
before its POST goes out. The summary's `live` counts the streams opened,
refused, dropped and silent, the opens that failed on the client (no file
descriptor or local port) apart from connections the server refused, reset or
let time out, the `reauth`, `reset` and `off` events, the reopens that lost
their place, the announcements whose POST failed, and, per stream, each
announcement's send to `change` event next to the POST's own answer time and the
client's own lag (how late a 100 ms tick fires). Each page then reads its
contest's clarifications as the web app's view does, 2.5 seconds after the
change plus up to 2 more drawn at random, one read for every change heard before
it goes out; a `reset` or a reopen that lost its place reads them again the same
way. The summary times each announcement's send to the answer of the read that
brought it (its max is the last seat's read), counts the reads, the failed ones
and the most in any one second, and times each stream from its end (a drop, or
`reauth`, which a server shutting down sends) to its next `ready`, which shows
how a reconnect storm after a server restart spreads out. The questions are all
posted before the replay, so during it a contest's clarification changes are its
announcements. The page polls keep their pace while a stream is open.

Each viewer holds a connection per poll and one for its stream: the workload
raises its open-file limit to the hard limit and warns when that is below what
the viewers need. A run from one address is also bounded by the local port range
(`net.ipv4.ip_local_port_range`, about 28,000 ports by default) per server
address and port.

`--time-scale` is real seconds per modeled second (`0` submits as fast as
`--concurrency` allows). `--max-contestants`, `--max-arrivals` and
`--unreliable <VERDICT>` cut a smaller run from the same data: the cut keeps the
arrivals' shape, and a verdict the sandbox does not give reliably is neither
expected nor counted against a solution. Its solutions are left out, and another
solution that gets it counts as tolerated. The mock sandbox enforces only the
wall-clock limit, so on it `TimeLimitExceeded` and `MemoryLimitExceeded` are
both unreliable. `plugin-e2e-support`'s `contest_day` test runs such a cut
against the shipped plugins in process. Next to it, `contest-day-batch` is the
same day without its communication problems, and `smoke` a contest day in
minutes, for a release check.

### Module layout

```
src/
├── main.rs           # `tokio::main` shim: parses CLI, calls `runner::run`
├── runner.rs         # phase orchestration + exit-code mapping
├── cli.rs            # clap definitions + Cli::validate
├── client.rs         # reqwest wrapper + token renewal + multipart
├── dto.rs            # mirrored server request/response types
├── error.rs          # StressError / StressResult
├── events.rs         # Event enum sent runners → ui
├── scenarios.rs      # scenario.toml loader and the embedded built-in scenario
├── bootstrap.rs      # registry resolution + problem creation
├── correctness.rs    # phase 1 runner
├── live.rs           # workload live event streams + announcement latency
├── replay.rs         # `replay`: a past contest played again, faster
├── load.rs           # phase 2 runner (rate limiter + hdrhistogram)
├── passthrough.rs    # phase 3 runner (sample-echo + liveness + determinism)
├── cleanup.rs        # best-effort delete of created resources
├── report.rs         # final summary block
└── ui/
    ├── mod.rs        # module declarations
    ├── plain.rs      # one structured line per event, no escape codes
    ├── theme.rs      # color + glyph capability detection (NO_COLOR, COLORTERM, TERM, LANG)
    ├── app.rs        # AppState + apply_event + tick + latency histogram
    ├── widgets.rs    # phase ladder, sparkline, latency bars, verdict chart, log table, in-flight gauge, full dashboard layout
    └── tui.rs        # alternate-screen lifecycle + tokio::select! loop on events / keys / 4 Hz tick
```

### Local dev workflow

```sh
# Build only stress-test (the workspace excludes it from default-members):
cargo build -p stress-test
cargo run -p stress-test -- --help

# Run against a local server:
docker compose up -d              # Postgres + Redis
cargo run -p server               # in another terminal
# Seed an admin (one-time): see the server crate's docs.
cargo run -p stress-test -- \
    --url http://localhost:3000 \
    --admin-username admin \
    --admin-password ...
```

### Fault scenarios

The `fault` subcommand writes transcript JSON artifacts for pre-release gates:

```sh
cargo run -p stress-test -- fault rolling-worker-restart \
  --redis-url redis://127.0.0.1:6379 \
  --restart-command 'docker compose restart worker' \
  --out rolling-worker-restart.json
```

If `--redis-url` is omitted, `cancel-storm` and `rolling-worker-restart` start
an ephemeral Redis testcontainer. Omit `--restart-command` for
`rolling-worker-restart` to simulate an abrupt leader death by abandoning the
cache-leader lease and waiting for TTL takeover.

### Real-server e2e test

`tests/e2e_real.rs` runs the bin against a live stack and asserts a clean PASS.
It's `#[ignore]`-by-default so it never runs under plain `cargo test`. Bring up
the full Docker stack (server + workers + Postgres + Redis) and seed an admin
first:

```sh
just e2e-docker-up
# seed an admin via your usual provisioning path, then:
STRESS_TEST_E2E_URL=http://127.0.0.1:3000 \
STRESS_TEST_E2E_USERNAME=admin \
STRESS_TEST_E2E_PASSWORD='<password>' \
    cargo test -p stress-test --test e2e_real -- --ignored
```

The test passes `--skip-load --json`, so it covers correctness + cleanup but
keeps wall-clock time down. Any non-zero exit or `result != "pass"` in the JSON
payload fails the test with the full stdout/stderr captured.

## For releases

### Building artifacts

Static musl binaries for x86_64 and aarch64 Linux ship via `cross`. Recipes live
in the workspace `justfile`:

```sh
just stress-test-linux-x86_64    # → dist/broccoli-stress-test-linux-x86_64
just stress-test-linux-aarch64   # → dist/broccoli-stress-test-linux-aarch64
just stress-test-all             # both targets + dist/SHA256SUMS
```

`tests/portability.rs` (Linux-only, gated on `STRESS_TEST_PORTABILITY=1`)
verifies each artifact is statically linked (`file` + `ldd`) and runs the binary
inside `alpine:3.18` to confirm it boots on a barebones libc-less host. Run it
after building:

```sh
just stress-test-portability
```

The harness is a no-op on non-Linux build hosts (cfg-gated to compile away).

### Published binaries

Pre-built binaries for Linux (x86_64, aarch64), Windows (x86_64), and macOS
(universal) are published with each tagged version. The `cross` recipes above
build the Linux targets locally; CI publishes the full matrix.

- **Recommended:** download from your Broccoli server at `<server>/downloads`.
  The binary served there is automatically version-matched to the server.
- **Alternative:** GitHub Releases at
  <https://github.com/THUSAAC-PSD/broccoli/releases>.

For air-gapped lab environments, the bundled-server distribution path means lab
clients only need to reach the Broccoli server, not GitHub.

### Verifying downloads

Each binary ships with a `.sha256` companion file:

```sh
sha256sum -c broccoli-stress-test-linux-x86_64.sha256
```

### Unsigned binaries

The v1 release does not code-sign the macOS or Windows artifacts. After
download:

- **macOS:**
  `xattr -d com.apple.quarantine ./broccoli-stress-test-macos-universal`
- **Windows:** Click "More info → Run anyway" on SmartScreen, or `Unblock-File`
  in PowerShell.
- **Linux:** `chmod +x ./broccoli-stress-test-linux-x86_64`.

### CLI/server version handshake

On startup, the CLI fetches `<server>/api/v1/version` and prints a warning to
stderr if its own compile-time version doesn't match the server. Pass
`--no-version-check` to skip the handshake entirely.

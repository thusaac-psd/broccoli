<div align="center">

<img src="website/static/img/logo.svg" alt="" width="96" height="96">

# Broccoli

**The online judge for running ICPC and IOI contests on the day, from the first
submission to the awards ceremony.**

[![CI](https://github.com/THUSAAC-PSD/broccoli/actions/workflows/ci.yml/badge.svg)](https://github.com/THUSAAC-PSD/broccoli/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/THUSAAC-PSD/broccoli?include_prereleases&sort=semver&label=release&color=27ad66)](https://github.com/THUSAAC-PSD/broccoli/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Docs](https://img.shields.io/badge/docs-docs.broccoli.run-12824a)](https://docs.broccoli.run/)

[Documentation](https://docs.broccoli.run/) ·
[Downloads](https://docs.broccoli.run/downloads/) · [Quick start](#quick-start)
· [Plugins](#built-on-plugins) ·
[简体中文文档](https://docs.broccoli.run/zh-CN/)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/scoreboard-dark.webp">
  <img alt="A frozen ICPC scoreboard for a 40-team regional, with first solves highlighted and pending submissions shown as question marks." src="docs/readme/scoreboard.webp" width="900">
</picture>

</div>

## About

Broccoli covers a contest day from start to finish: teams submit, judges answer
questions, volunteers deliver balloons, a stream goes out, and the results are
revealed at the end. Submissions are judged in an
[isolate](https://github.com/ioi/isolate) sandbox, and each worker judges one at
a time so every team gets the same machine; add workers to judge faster. Release
bundles include every image and dependency, so it also runs in a lab with no
internet access. Contest formats, languages and checkers are WebAssembly
plugins, and so are most of the features below.

## Features

### For contestants

<img src="docs/readme/problem.webp" alt="A problem page with a statement typeset in KaTeX, a countdown to the end of the contest, a clarification strip and a Submit button." width="100%">

Statements render Markdown and KaTeX, samples copy in one click, and questions
about a problem sit right above it. Submit from the browser or from the
[`broccoli` CLI](https://docs.broccoli.run/cli/contestant/), which logs in,
tests against samples, submits and watches the contest from a terminal. C, C++,
Python 3, Java, Kotlin, Rust, Go, Pascal and JavaScript work out of the box, and
the whole interface is available in English and Simplified Chinese.

### For judges

<img src="docs/readme/qa.webp" alt="The Q&A desk: a queue of unanswered questions on the left, the selected question and an answer box with canned replies on the right." width="100%">

The Q&A desk works like an inbox: claim a question, answer it with a canned
reply, answer several at once, or publish the answer to every team. Judges also
get a live scoreboard while contestants see the frozen one, rejudges you review
before they apply, an
[integrity review](https://docs.broccoli.run/running-contests/integrity-review/)
of logins and IPs, and a
[similarity check](https://docs.broccoli.run/running-contests/similarity-check/)
powered by [Dolos](https://dolos.ugent.be) that runs locally and never sends
code anywhere.

### For the awards ceremony

<img src="docs/readme/results-presentation.webp" alt="The results presentation on a projector: the final standings revealed from the bottom up, with a bronze medal line and first solves highlighted." width="100%">

When the contest ends, reveal the frozen board one submission at a time on the
projector, with medal lines, first-solve cards and keyboard control from the
presenter's laptop.

### For the broadcast

<table>
  <tr>
    <td width="50%"><img src="docs/readme/director-console.webp" alt="The director console with Preview and Program monitors, shot buttons and a list of suggested moments."></td>
    <td width="50%"><img src="docs/readme/broadcast-overlay.webp" alt="The scoreboard overlay as it appears in OBS: standings, a feed of new submissions and a lower bar with the time left."></td>
  </tr>
  <tr>
    <td>The director console cuts between scenes with a Preview and Program
    monitor, and suggests moments worth a shot.</td>
    <td>Overlays are browser sources for OBS: the board, team cards, problem
    stats, first solves and lower thirds.</td>
  </tr>
</table>

### For the operators

<img src="docs/readme/operations.webp" alt="The operations dashboard: an attention list, verdict time, queue depth, worker health and a chart of submissions judged per minute." width="100%">

The operations dashboard tells you what needs attention right now: slow
verdicts, offline workers, unanswered questions and contestants reporting
problems, with queue, worker, log and infrastructure tabs behind it. Hold
judging, pause the contest, give a team extra time, and
[archive everything](https://docs.broccoli.run/running-contests/archives/) into
one file when the day is over.

<details>
<summary><b>And more</b></summary>

<br>

- [Balloons](https://docs.broccoli.run/plugins/balloons/): a phone-first queue
  for runners, a seat plan and a desk view, with balloons held during the
  freeze.
- [Printing](https://docs.broccoli.run/plugins/printing/): contestants print
  code from the browser, and a print station turns each request into a
  syntax-highlighted PDF.
- [Problem import](https://docs.broccoli.run/running-contests/importing-problems/)
  from common package formats, interactive and communication problems, and
  testlib checkers.
- [Pausing a contest](https://docs.broccoli.run/running-contests/pausing-a-contest/)
  and
  [per-contestant time](https://docs.broccoli.run/running-contests/contestant-time/)
  that move every clock and the board with it.
- A public ranklist, live updates without a page refresh, and a stress test to
  rehearse a contest's peak load before the day.

</details>

## Quick start

### Run a contest

Each [release](https://github.com/THUSAAC-PSD/broccoli/releases) ships a
platform bundle with an installer that sets up one role per machine.

```bash
VERSION=v0.3.0-rc.18   # pick the latest from the Releases page
curl -LO "https://github.com/THUSAAC-PSD/broccoli/releases/download/$VERSION/broccoli-platform-$VERSION.tar.gz"
tar -xzf "broccoli-platform-$VERSION.tar.gz" && cd "broccoli-platform-$VERSION"

./install.sh infra     # PostgreSQL, Redis and object storage
./install.sh server    # the API server and the web app
./install.sh worker    # one judge per machine
```

Run `./install.sh single-host` to try everything on one machine. The
[downloads page](https://docs.broccoli.run/downloads/) covers checksums,
container images, the mainland China mirror and air-gapped venues.

### Develop locally

You need Rust nightly with the `wasm32-wasip1` target, Node.js 24 with pnpm 10,
Docker, and [`just`](https://github.com/casey/just). The judge worker needs
`isolate` and cgroup v2, so it runs natively on Linux only; on macOS, run it in
Docker (below).

```bash
docker compose up -d                                  # PostgreSQL, Redis, SeaweedFS
cp config/config.example.toml config/config.toml
just install && just build-js && just build-plugins
just server                                           # http://127.0.0.1:3000
just dev-web                                          # http://localhost:5173, in another terminal
```

#### Judge with isolate on macOS

`just up-worker` builds the worker image, with isolate and the contest
toolchains, and runs it in a privileged Linux container beside the other
services:

```bash
just up-worker                  # docker compose --profile worker up -d --build
docker compose logs -f worker   # "cgroup v2 setup complete", then the worker's log
just down                       # stops the worker too
```

It judges for the server `just server` runs on the host: it reaches the same
PostgreSQL and Redis by service name and reads blobs from the same store. That
is the example config's `database` backend; if your `config/config.toml` uses
`object_storage`, start it with `BROCCOLI_STORAGE_BACKEND=object_storage`. Until
the server runs, the worker logs that it is waiting for the platform clock. Run
`just up-worker` again after changing the worker to rebuild it.

- Use a Docker that runs a cgroup v2 Linux VM and allows privileged containers.
  [OrbStack](https://orbstack.dev) is the quickest on a Mac; Docker Desktop and
  Colima run the same compose file. If the VM lacks something, the container
  exits with an `ERROR:` line saying what.
- On Apple Silicon the image is built for arm64, so programs run natively, but
  run and compile times are an ARM CPU's in a VM. Set time limits on the x86_64
  Linux hardware the contest uses.
- Leave `DOCKER_DEFAULT_PLATFORM` unset: an amd64 image runs under emulation,
  where isolate cannot load its seccomp filter.
- The first build compiles the worker in release mode and takes a while.
  `BROCCOLI_WORKER_TARGET=runtime-icpc just up-worker` builds a smaller image
  with only C, C++, Python and Java.

<details>
<summary><b>Everyday commands</b></summary>

<br>

```bash
just server              # Run the API server
just worker              # Run the judge worker (Linux only)
just up-worker           # Run the judge worker in Docker (macOS)
just dev-web             # Frontend dev server with hot reload
just dev                 # All JS packages in parallel dev mode

just build               # Build the default Rust crates
just build-js            # Build all JS packages
just build-plugins       # Build every plugin and test fixture plugin
just build-plugin plugins/ioi --install   # Build one plugin

just test                # Run Rust tests
just test-plugins        # Run every plugin crate's tests
just test-sandbox        # Run the isolate suites (needs isolate)
just clippy              # Lint Rust, as CI does
just lint-js             # Lint JS
just format-check        # Check formatting
just check-all           # The CI checks for Rust and JS, plugins included
```

The Docker services bind to `127.0.0.1` and need no setup: PostgreSQL on 5433,
Redis on 6379, and SeaweedFS on 8333 (S3) and 9333 (master). With the server
running, the API reference is at `http://127.0.0.1:3000/swagger-ui` and
`http://127.0.0.1:3000/scalar`.

`config/config.toml` holds only what a node cannot derive: the database, Redis
and object storage URLs, and the secrets. Everything else has a default or is
derived from the machine, and any key can be set with a `BROCCOLI__` environment
variable, such as `BROCCOLI__DATABASE__URL`. The
[configuration reference](release/docs/configuration-reference.md) lists the
advanced overrides.

</details>

## Tools

Besides the server and the web app, Broccoli comes with these command line
tools. Each release includes builds of the first three for Linux, macOS and
Windows.

| Tool                    | What it does                                                                                                      | Docs                                                                                                                           |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `broccoli`              | The contestant CLI: log in, read problems, test against samples, submit, ask questions and watch the contest live | [Contestant CLI](https://docs.broccoli.run/cli/contestant/)                                                                    |
| `broccoli-stress-test`  | Drives a server with simulated contestants and checks every verdict, to rehearse a contest's peak load            | [Stress test](https://docs.broccoli.run/downloads/#stress-test), [README](packages/stress-test/README.md)                      |
| `broccoli-print-client` | Runs beside a printer and turns each print request into a syntax-highlighted PDF                                  | [Print stations](https://docs.broccoli.run/downloads/#print-stations), [Printing](https://docs.broccoli.run/plugins/printing/) |
| `broccoli-dev`          | Scaffolds, builds and watches plugins (build it from this repository)                                             | [README](packages/dev-cli/README.md)                                                                                           |

## Built on plugins

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="website/static/img/architecture.dark.svg">
  <img alt="The web frontend calls the Broccoli server over a REST API. The server holds state in PostgreSQL and object storage, runs plugins as WASM modules, and dispatches judging work to sandboxed workers over a Redis queue." src="website/static/img/architecture.svg" width="760">
</picture>

The server owns all state, runs plugins as sandboxed WebAssembly modules, and
hands judging work to workers over a Redis queue. The ICPC and IOI formats, the
languages, the checkers, balloons, printing and the broadcast studio are all
plugins, written against the same SDK you can use.

A plugin can hook into the submission lifecycle, serve HTTP routes, declare
settings that render as admin forms, ship translations, and add pages or fill
named slots in the web app with React components.

```bash
cargo run -p broccoli-dev-cli -- plugin new my-plugin --full
just build-plugin plugins/my-plugin --install
```

Start with
[Building plugins](https://docs.broccoli.run/building-plugins/getting-started/)
in the docs, then the [`broccoli-dev` CLI](packages/dev-cli/README.md), the
[server SDK](packages/server-sdk) and the [web SDK](packages/web-sdk).

<details>
<summary><b>Repository layout</b></summary>

<br>

```
broccoli/
├── packages/
│   ├── server/           # HTTP/API server (Axum, SeaORM, Extism plugin host)
│   ├── worker/           # Judge worker: compile, run, check (Linux only)
│   ├── web/              # Web frontend (React 19, React Router 7, Monaco)
│   ├── web-sdk/          # Frontend SDK: UI kit, plugin slots, i18n, theming
│   ├── server-sdk/       # Rust SDK for writing backend WASM plugins
│   ├── broccoli-types/   # Types the plugin SDK and the host share
│   ├── api-types/        # REST request and response types
│   ├── plugin-core/      # Plugin runtime, registry, manifest parsing
│   ├── common/           # Shared host types (verdicts, statuses, storage, clock)
│   ├── mq/               # Redis Streams message queue
│   ├── cli-core/         # Shared CLI library (API client, session, TUI, TLS)
│   ├── contestant-cli/   # broccoli CLI: submit, test, watch contests
│   ├── dev-cli/          # broccoli-dev CLI: scaffold, build, watch plugins
│   ├── broccoli-compare/ # Output comparator the worker runs in the sandbox
│   ├── source-guard/     # Refuses disallowed pragmas before a C/C++ compile
│   ├── stress-test/      # Pre-contest load and correctness harness
│   ├── repo-guards/      # Repository-wide guards run by cargo test
│   └── test-support/     # Test harness shared by the server's test trees
├── plugins/
│   ├── icpc/, ioi/                  # Contest formats
│   ├── codelink-qualifier/, codelink-bracket/
│   ├── batch-evaluator/             # Standard compile, run, check pipeline
│   ├── communication-evaluator/     # Interactive and communication problems
│   ├── standard-checkers/           # Output comparison (exact, tokens, testlib)
│   ├── standard-languages/          # Default language definitions
│   ├── problem-importers/           # Problem package import
│   ├── balloons/, print/            # Contest floor logistics
│   ├── studio/                      # Broadcast director console and overlays
│   ├── dolos/                       # Similarity check
│   ├── cooldown/, submission-limit/ # Submission rules
│   └── broccoli-en/, broccoli-zh-cn/ # Language packs
├── website/              # Documentation site (Docusaurus, English and zh-CN)
├── release/              # Release bundles, installers and operator docs
├── docs/                 # Build, release and authoring notes
├── scripts/              # Plugin build, test and lint scripts
├── examples/             # Example plugin
└── config/               # Configuration (config.example.toml)
```

Backend: Rust with Axum, SeaORM on PostgreSQL, Extism for WASM and a Redis
Streams queue. Frontend: TypeScript with React 19, React Router 7, Tailwind CSS,
Radix UI, Monaco and TanStack Query. Infrastructure: PostgreSQL 17, Redis 7,
SeaweedFS and isolate.

</details>

## Contributing

Bug reports and pull requests are welcome. Open work lives in
[GitHub issues](https://github.com/THUSAAC-PSD/broccoli/issues), and
[AGENTS.md](AGENTS.md) holds the rules the codebase follows, for people and
coding agents alike. Release and deployment notes for operators are in
[`docs/release.md`](docs/release.md).

## License

Broccoli is released under the [MIT License](LICENSE).

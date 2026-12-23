# AGENTS.md

Guidance for coding agents working in this repository. When this file and the
repo disagree, trust the repo (`Cargo.toml`, the package manifests, the
`justfile`) and fix this file.

Rules for one part of the tree sit beside it. Read the one that covers what you
are changing before you change it:

- [packages/server/AGENTS.md](packages/server/AGENTS.md): handlers, errors,
  migrations, the host side of plugins.
- [packages/server/src/services/judging/AGENTS.md](packages/server/src/services/judging/AGENTS.md):
  claiming, dispatching, retrying and recording work.
- [packages/web/AGENTS.md](packages/web/AGENTS.md): the web app, the web SDK and
  every plugin frontend, including page layout and Chinese text.
- [plugins/AGENTS.md](plugins/AGENTS.md): plugin crates, manifests, language
  packs and plugin tests.

## Git and pull requests

- `git stash`, `git reset --hard`, a force-push and other commands that discard
  work run only when the user asks for them. Other agents and the user may have
  uncommitted work in the same checkout, so preserve changes you did not make.
- Commits: one per logical change, a single-line Conventional Commits subject,
  no body or trailers, no em dashes, authored with the maintainer's git identity
  configured in the repository.
- Pull requests: one per area, opened as a draft and squash-merged in a stated
  order. On a draft CI skips the plugin e2e and sandbox jobs; mark it ready to
  run them all, and merge only once that run's `CI passed` is green.

## Platform rules

- The host knows nothing about individual plugins. Server, worker, web app and
  SDKs never name a plugin, its routes, its tables or its verdicts; a plugin
  reaches the platform only through the generic hooks, host functions, slots and
  permissions every plugin gets.
- Fix the class of problem, not the symptom. When a bug has a cause that other
  code can hit too, fix the cause and pin it with a test or invariant check,
  written first and seen failing. Prefer making the mistake impossible (a type,
  one shared rule), then a guard (see Guards), then a written rule. That is the
  task's scope; cleanup the fix does not need is a separate issue.
- Throughput matters: a contest is thousands of contestants submitting at once.
  A request or judging path keeps its database round trips and locks bounded per
  call, and a change to one is load-tested (`broccoli-load-test`).
- No compatibility shims while there are no deployments. Change the schema, the
  wire format or a config key outright; do not keep the old shape alongside.
- Deterministic tests only. No sleeps to wait for state, no dependence on
  wall-clock timing, ordering of concurrent tasks or the network; drive time and
  ordering explicitly.
- Never compare wall clocks across nodes. Use `common::clock::PlatformClock`
  (the database clock) or Redis `TIME` for anything two nodes must agree on.
- Contests run on closed lab networks: no internet access and often no NTP.
  Release bundles carry everything they need: nothing at install or run time may
  fetch from the internet, and nothing may assume host clocks agree.
- Out of the box: operators set only secrets and URLs. Every other setting is
  derived from the machine and the request or has a working default
  (`release/docs/configuration-reference.md`). Add no key whose value can be
  derived.
- Comments and docs describe the code as it is now, in the present tense: the
  rule and the reason. No history ("used to", "previously", "the fix"), no
  commit SHAs, no task, review or plan labels.
- Worker concurrency stays 1 (`worker.max_concurrency`) so every submission is
  judged under the same load, for fairness. Scale by adding workers.
- A node's default id has one rule, in the binary
  (`common::node_identity::default_node_id`, printed by `--node-id`). Installers
  never derive one: they ask the role's image and record its answer.
- In the CLIs, a request path names a contest or problem only by
  `broccoli_cli_core::ids::{ContestId, ProblemId}`. Text a user typed reaches a
  request only as a query value (`ApiClient::get_query`), never in a URL path.

## Duplication

- Grep for an existing helper before adding one. Reviewers treat a hand-rolled
  duplicate of a shared utility as blocking.
- Extract instead of writing a third copy of a pattern, or copying a block of
  about 20 lines or more. Where a boundary forbids sharing (WASM guest and host,
  Rust and TypeScript), a comment at each copy names the other, a test pins them
  equal, and the pair goes in `docs/plans/dedup-backlog.md`.
- Types the guest SDK and the host share live in `packages/broccoli-types`;
  request and response types a Rust client reads live in `packages/api-types`.

## Repo map

A Rust and pnpm monorepo for an online judge with a WASM plugin system.

- `packages/server`: the axum API server.
- `packages/worker`: consumes tasks from the queue and runs them in the isolate
  sandbox (Linux only).
- `packages/plugin-core`: the plugin runtime (manifest, registry, instance
  pools, hooks, plugin HTTP).
- `packages/common` (verdicts, storage, the platform clock, database helpers),
  `packages/mq` (the Redis Streams queue), `packages/api-types` (REST types).
- `packages/server-sdk` and `packages/broccoli-types`: the Rust SDK for plugins,
  published to crates.io. Change them together with the host side they mirror.
- `packages/web` and `packages/web-sdk`: the web app and the published SDK that
  plugin frontends build against.
- `packages/cli-core`, shared by `packages/contestant-cli` (`broccoli`) and
  `packages/dev-cli` (`broccoli-dev`).
- `packages/test-support`: the in-process test apps, `test_support::app` (a
  server) and `test_support::e2e` (a server and its workers).
- `packages/repo-guards`: repository-wide guards run by `cargo test`.
- `packages/stress-test`, `packages/broccoli-compare` and
  `packages/source-guard` are workspace members but not default ones: build them
  with `-p <name>`. The last two are static binaries judging mounts into the
  sandbox.
- `plugins/<plugin>`: every plugin, outside the root workspace, with its
  host-side tests in `plugins/<plugin>/e2e`, inside it.
- `third_party/extism`: extism 1.41.0, vendored and patched. Its `README.md`
  lists the changes; edit it there, never in the cargo registry.
- `website`: the docs site, English and zh-CN, with its own lockfile.
- `.agents/skills`: task recipes, plain Markdown any agent can read
  (`.claude/skills` is a symlink to it). Each `CLAUDE.md` only imports the
  `AGENTS.md` beside it; write rules in the `AGENTS.md`.

Shared JavaScript versions live in the `catalog:` of `pnpm-workspace.yaml`.

## Picking up work

- Open work is GitHub issues; designs in progress are `docs/plans/`. Nothing
  else tracks state: write no status files.
- Work you find but do not do becomes an issue, never a comment in the code.

## Guards

A guard fails the build with every finding and its fix. When one fires, fix the
code; never widen an allowlist or add a marker to get past it unless the fix
line says that is the fix.

`cargo test -p repo-guards` takes seconds:

- `silent_fallbacks`: stored or configured data that does not deserialize is an
  error, never a bare default.
- `excuse_comments`: no TODO, FIXME, XXX or HACK, no "workaround", "for now" or
  "keep ... in sync" comments. A copy a boundary forces says `pinned by <test>`.
- `crate_graph`: host crates depend only on their row of `ALLOWED`, nothing
  depends on a plugin crate, plugins depend only on the SDK.
- `core_names_no_plugin`: nothing under `packages/` names a shipped plugin. Use
  a fixture plugin, or move the test to `plugins/<plugin>/e2e`.
- `contest_clock`: plugins read contest time through the SDK's contest clock,
  never the raw `start_time` or `end_time`, since a pause moves the end.
- `build_scripts`: a build script reads `CARGO_MANIFEST_DIR` at run time.
- `agent_docs`: agent files stay short, and the paths they name exist.

Others: `source_invariants` and `migration::tests` in the server,
`host_code_text` and `host_code_level` in `packages/api-types`, Clippy's
`disallowed-methods` and `disallowed-types`, and the ESLint rules (`pnpm lint`).

## Commands

`just --list` shows every recipe. The ones a change usually needs:

```bash
cargo test -p <crate>                          # one crate
cargo test -p server --test integration <name> # one server test
cargo clippy -p <crate> --all-targets --locked -- -D warnings
cargo fmt --all
RUSTDOCFLAGS="-D warnings" cargo doc -p <crate> --no-deps --locked
pnpm install && pnpm --filter @broccoli/web-sdk build   # before web work
pnpm lint && pnpm typecheck && pnpm test
pnpm --filter @broccoli/web test:e2e           # browser checks (pnpm build first)
just build-plugins                             # every plugin and test fixture
just test-plugin plugins/ioi                   # a plugin's unit tests
just test-plugin-e2e ioi                       # a plugin's end-to-end tests
just clippy-plugins
just gen-api                                   # web SDK API types from OpenAPI
just e2e-local                                 # every e2e target, mock sandbox
just check-all                                 # the CI checks for Rust and JS
cd website && pnpm build                       # docs; fails on broken links
```

`docker compose up -d` runs Postgres (5433), Redis (6379) and SeaweedFS (8333)
on loopback with the credentials `config/config.example.toml` uses. The server
logs in as the non-superuser role `broccoli`, which needs `CREATEROLE`.

## Testing

- Run the tests of what you changed, and see the change work in the running app
  when it has visible behaviour (`broccoli-run-stack`). CI runs the full suites
  on every push to a ready pull request; run `just check-all` yourself for a
  change that crosses crates, and `cargo fmt` always.
- Server tests start Postgres and Redis through testcontainers, so they need
  Docker; plugin-loading tests need `just build-plugins` first.
- `E2E_SANDBOX_BACKEND=mock` runs the e2e tests without isolate. For the real
  sandbox, after a change to the worker, the sandbox or judging, use
  `broccoli-isolate-suites`.
- `packages/` tests only contracts, with no plugin or with the generic fixture
  plugins under `packages/server/tests/fixtures*`. A plugin's behaviour is
  tested beside the plugin.
- A submission reads `Judged` before its after-judging hooks run: an e2e test
  that inspects what judging did waits for `E2eTestApp::judging_idle`.
  `pause_worker` holds operations queued, and `reconcile_plugins` applies a
  change another replica published.
- The stress test's workloads are data (`packages/stress-test/scenarios`), never
  a contest or problem type named in its code.
- Release shell tests (`release/test`, `release/*/test`) put `release/test/bin`
  first on `PATH`; its `docker` answers an image's `--node-id` question and
  passes everything else to the real engine.

# AGENTS.md

Guidance for coding agents working in this repository. When this file and the
repo disagree, trust the repo (`Cargo.toml`, the package manifests, the
`justfile`) and fix this file.

## Non-negotiables

- Never run `git stash`, `git reset --hard`, a force-push, or other destructive
  commands unless the user explicitly asks for them.
- Preserve unrelated local changes.
- Prefer small, targeted edits over broad refactors.
- Validate with the smallest relevant command before finishing.
- Commits: one per logical change, a single-line Conventional Commits subject,
  no body or trailers, no em dashes, authored with the maintainer's git identity
  configured in the repository.
- Pull requests: one per area, opened as a draft so CI runs on every push, and
  squash-merged in a stated order.

## Platform rules

- The host knows nothing about individual plugins. Server, worker, web app and
  SDKs never name a plugin, its routes, its tables or its verdicts; a plugin
  reaches the platform only through the generic hooks, host functions, slots and
  permissions every plugin gets.
- Fix the class of problem, not the symptom. When a bug has a cause that other
  code can hit too, fix the cause and pin it with a test or invariant check,
  written first and seen failing. Prefer making the mistake impossible (a type,
  one shared rule), then a guard (see Guards), then a written rule here. Two
  copies kept equal by a test are a last resort for a boundary that forbids
  sharing; otherwise extract.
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
  derived from the machine and the request or has a working default.
- Comments and docs describe the code as it is now, in the present tense: the
  rule and the reason. No history ("used to", "previously", "the fix"), no
  commit SHAs, no task, review or plan labels.
- Worker concurrency stays 1 (`worker.max_concurrency`) so every submission is
  judged under the same load, for fairness. Scale by adding workers.
- A node's default id has one rule, in the binary
  (`common::node_identity::default_node_id`, printed by `--node-id`). Installers
  never derive one: they ask the role's image and record its answer.

## Repo shape

Broccoli is a Rust and pnpm monorepo for an online judge with a WASM plugin
system.

### Rust workspace

Members of the root `Cargo.toml` workspace:

- `packages/api-types` (`broccoli-api-types`): the REST request and response
  types the server serializes and the Rust clients read.
- `packages/cli-core` (`broccoli-cli-core`): the CLI API client, credentials and
  session shared by both CLIs.
- `packages/common`: shared host types (verdicts, statuses, storage, the
  platform clock, the database helpers).
- `packages/mq`: the Redis Streams message queue.
- `packages/plugin-core`: the plugin runtime (manifest, registry, instance
  pools, hooks, host-function plumbing, plugin HTTP).
- `packages/server`: the axum API server.
- `packages/worker`: the judge worker. It consumes judging and operation tasks
  from the MQ and runs them in the isolate sandbox (Linux only).
- `packages/test-support`: the test harness. `test_support::app` is the
  integration app (one server in process, no workers) and `test_support::e2e`
  the end-to-end app (a server and its workers in process, booted with a chosen
  plugin set, `PluginSet`, and sandbox backend, `SandboxBackend`, and driven
  through typed API helpers). It names no plugin: the identifiers its helpers
  create with come from the test (`JudgingProfile`).
- `packages/contestant-cli` (`broccoli-contestant-cli`, the `broccoli` binary)
  and `packages/dev-cli` (`broccoli-dev-cli`, the `broccoli-dev` plugin tool).
- `packages/stress-test`, `packages/broccoli-compare` and
  `packages/source-guard` (`broccoli-source-guard`): members but not
  `default-members`, so build them with `-p <name>`. The last two are the
  worker's platform tools, static binaries judging mounts into the sandbox.
- `packages/repo-guards`: repository-wide guards run by `cargo test` (source
  scans and the crate graph; see Guards).
- `plugins/<plugin>/e2e` (`<plugin>-e2e`) and `plugins/e2e-support`
  (`plugin-e2e-support`): each plugin's host-side tests, members of this
  workspace (the `plugins/*/e2e` glob) but not `default-members`. See "Where
  tests live" below.
- A plugin's native tools, such as `plugins/studio/feeds` (`broccoli-feeds`, the
  media relay): standalone programs that reach the server over HTTP only. Each
  is listed as a member and has its own row in the crate graph. Only its own
  plugin's test crate depends on it. Its end-to-end tests run the pinned
  MediaMTX (`MEDIAMTX="$(scripts/fetch-mediamtx.sh)"`), which the `just` test
  recipes and CI fetch, and the capture agent's runs the system's ffmpeg
  (`FFMPEG`, `ffmpeg` on the `PATH` in the `just` recipes; CI installs the
  distribution's).

`third_party/extism` is extism 1.41.0 vendored as a `[patch.crates-io]`, with
fixes to how a call's deadline, cancel and store reset interact;
`third_party/extism/README.md` lists the changes. Edit it there, never in the
cargo registry.

Path dependencies outside the members list, published to crates.io:

- `packages/broccoli-types`: the types the guest SDK and the host share.
- `packages/server-sdk` (`broccoli-server-sdk`): the Rust SDK for backend WASM
  plugins.

Plugin crates under `plugins/` stay out of the workspace: each pins its own
`[workspace]` root, has its own `Cargo.lock` and builds to `target/plugins`.

### JavaScript workspace

One pnpm workspace (`pnpm-workspace.yaml`) and one `pnpm-lock.yaml` cover:

- `packages/web-sdk` (`@broccoli/web-sdk`)
- `packages/web` (`@broccoli/web`)
- every plugin frontend, at `plugins/<plugin>/frontend`

Shared tool and library versions live in the `catalog:` of
`pnpm-workspace.yaml`. The documentation site under `website/` keeps its own
lockfile.

### Plugins

- Every plugin lives at `plugins/<plugin>/` with a `plugin.toml`, an optional
  Rust crate (`Cargo.toml`, `src/`) for the backend WASM module, an optional
  `frontend/` and optional `i18n/`.
- Every language of the host UI is a language pack: a plugin whose manifest
  declares `[language_pack] locale` (`broccoli-en`, `broccoli-zh-cn`). The packs
  are the only source of host strings, one enabled pack per locale (enabling a
  second answers `LANGUAGE_PACK_TAKEN`). An identifier's name is served only
  from the plugin it resolves to (`plugin_core::i18n::served_translations`). A
  plugin id is never a host key namespace
  (`broccoli_api_types::plugin_id::is_host_namespace`, derived from the English
  pack by `api-types/build.rs`), so a plugin's own keys are never the host's.
  Every tool that names a plugin id (the server's `PluginId`, plugin loading and
  upload, `broccoli-dev plugin new`) applies the one rule,
  `broccoli_api_types::plugin_id::check_plugin_id`.
  `packages/web/scripts/language-packs.ts` embeds the packs in the repo into the
  web build (`src/lib/i18n/packs.gen.ts`, generated by Vite, `pnpm typecheck`
  and `pnpm lint`) as the offline snapshot, and the message key type comes from
  the English pack. Packs the server serves override the embedded ones. Other
  plugins translate only their own keys.
- The server's test fixture plugins live under `packages/server/tests/fixtures`
  and `packages/server/tests/fixtures_timer_negative`, generic plugins written
  for testing; a plugin's own fixture plugins live under
  `plugins/<plugin>/e2e/fixtures`. `just build-plugins` builds them all with the
  real plugins.

### Agent skills

Skills live in `.agents/skills/`, plain Markdown any agent can read.
`.claude/skills` is a symlink to that directory, so edit `.agents/skills/` only.

- Verification: `broccoli-run-stack` (the whole stack locally),
  `broccoli-isolate-suites` (the real-sandbox suites, in a privileged
  container), `broccoli-load-test`, `broccoli-web-screenshots` (Playwright),
  `broccoli-ci-failures` (read a failing job with `gh api`).
- Process: `broccoli-multi-agent` (parallel streams, review, merge order, the
  release bar).
- Contests: `broccoli-contest-readiness` (checks and fleet sizing before a
  contest), `broccoli-contest-day-ops` (watching and triage during one),
  `broccoli-production-roll` (a release, hotfix or plugin onto a deployment),
  `broccoli-contest-archive` (keep a verified record, then tear down),
  `broccoli-contest-data-export` (pseudonymised data for others). Each covers
  cloud deployments and air-gapped labs.
- Contest integrity: `broccoli-ai-use-review` (export a contest and read each
  team's history for AI-written code).
- Docs: `broccoli-docs` and its audience skills, `broccoli-diagrams`.

## Picking up work

- Open work is GitHub issues; designs in progress are `docs/plans/`. Nothing
  else tracks state: write no status files.
- Read the issue, then the code it names, then the guards below that will hold
  the change to the rules.
- Verify in the running app with a skill, not only in tests, and run what CI
  runs before you push (Testing guidance).
- Work you find but do not do becomes an issue, never a comment in the code.

## Guards

Each guard fails the build with every finding and its fix. When one fires, fix
the code; never widen an allowlist or add a marker to get past it unless the fix
line says that is the fix.

| Guard                                           | Enforces                                                                                                                                                                                                                                          | When it fires                                                                                                                                          |
| ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `repo-guards` `silent_fallbacks`                | Stored or configured data that does not deserialize is an error                                                                                                                                                                                   | Propagate with `?` (in a plugin, `ConfigResult::parse`, `host.storage.get_json`), or an `Err` arm that logs or names the failure, never a bare default |
| `repo-guards` `excuse_comments`                 | No TODO, FIXME, XXX or HACK markers, and no "workaround", "for now" or "keep ... in sync" comments                                                                                                                                                | Fix the code or open an issue and delete the comment; a copy a boundary forces says `pinned by <test>` and goes in `docs/plans/dedup-backlog.md`       |
| `repo-guards` `crate_graph`                     | Host crates depend only on their row of `ALLOWED`; nothing depends on a plugin crate; plugins depend only on the SDK                                                                                                                              | Depend on what the row allows; a new crate or host edge is a table change made on purpose                                                              |
| `repo-guards` `build_scripts`                   | A build script reads `CARGO_MANIFEST_DIR` at run time: an `env!` one is baked in and reused across checkouts sharing a target dir                                                                                                                 | Use `std::env::var("CARGO_MANIFEST_DIR")`                                                                                                              |
| `repo-guards` `core_names_no_plugin`            | No Rust source or manifest under `packages/` names a shipped plugin (names read from `plugins/*/plugin.toml`)                                                                                                                                     | Use a fixture plugin or a neutral name, or move the test to `plugins/<plugin>/e2e`                                                                     |
| `repo-guards` `contest_clock`                   | Plugin Rust and SQL never read the contest's raw `start_time` or `end_time` (outside its length, or with a `// raw-contest-time: <reason>` comment): a pause stops the contest's clock and moves its end                                          | Use `broccoli_server_sdk::contest::elapsed_ms_sql` / `end_ms_sql` in SQL, `instant_ms_sql` with `contest::clock` in Rust                               |
| ESLint `boundaries/import-boundary`             | The web app never imports a plugin, the SDK neither, and a plugin imports only `@broccoli/web-sdk/<subpath>`                                                                                                                                      | Import through the SDK's published subpath; move shared code into the SDK                                                                              |
| `server` `source_invariants`                    | Host functions keep the errors they meet as sources, no `block_in_place` in host functions, a plugin's text reaches the log only through `guest_log`, audited entity access from handlers, configs written only through `services::plugin_config` | Follow the message: keep the source error, use the service, or add the `visibility-bypass-audited:` reason the check asks for                          |
| `migration::tests`                              | The migrations create the schema the code expects and upgrade a released database                                                                                                                                                                 | Add a new `mNNNN_` migration; never edit a shipped one                                                                                                 |
| `api-types` `host_code_text`, `host_code_level` | Every host code has `apiError.<CODE>` text in every pack and a declared log level                                                                                                                                                                 | Add the pack text and the level                                                                                                                        |
| Clippy `disallowed-methods`, `disallowed-types` | No host wall clock; handlers use `AppQuery` and `AppPath`                                                                                                                                                                                         | Use `PlatformClock` or SQL `now()`; use the app extractors                                                                                             |
| ESLint `Date.now`, `new Date()`                 | The web reads the server clock                                                                                                                                                                                                                    | `serverNow()`, `useServerNow()`, `performance.now()` for elapsed time                                                                                  |
| ESLint heavy imports                            | Monaco and KaTeX load only from `*.impl` modules                                                                                                                                                                                                  | Import them from an `*.impl` module reached through `lazyImpl`                                                                                         |
| ESLint `query/*`, `no-restricted-syntax`        | A query's failure is shown, never read as empty data; polls back off                                                                                                                                                                              | Render through `QueryView` or `useQueryState()`                                                                                                        |
| ESLint `i18next/no-literal-string`, `a11y/*`    | User-facing text comes from packs; controls are labelled                                                                                                                                                                                          | Use a translation key; label the control                                                                                                               |
| ESLint `switch-exhaustiveness-check`            | A switch over a union names every member                                                                                                                                                                                                          | Add the case, or `satisfies never` in the default                                                                                                      |

## Commands

Prefer the `justfile` recipes; each maps to the plain command shown.

### Rust

```bash
cargo build                       # just build (default members)
cargo test --workspace --exclude stress-test   # just test (builds plugins first)
cargo test -p server              # just test-crate server
cargo clippy --workspace --all-targets --locked -- -D warnings   # just clippy
cargo fmt --all -- --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo run -p server               # just server
cargo run -p worker               # just worker (builds the platform tools first)
```

### JavaScript

```bash
pnpm install                      # just install
pnpm build                        # just build-js
pnpm dev                          # just dev
pnpm --filter @broccoli/web dev   # just dev-web
pnpm --filter @broccoli/web-sdk build   # just build-sdk
pnpm lint                         # just lint-js (one eslint run over every TS project: a 4 GiB heap)
pnpm format                       # just format
pnpm format:check                 # just format-check
pnpm test
pnpm typecheck
pnpm --filter @broccoli/web test:e2e   # browser checks of the built app (pnpm build first)
```

### Plugins and other recipes

```bash
just build-plugins                # every plugin and server test fixture
just build-plugin plugins/ioi --install
just test-plugins                 # each plugin crate's tests
just test-plugin-e2e ioi          # a plugin's end-to-end tests (cargo test -p ioi-e2e)
just clippy-plugins               # plugin crates for the target each ships as, and the server SDK guest build
just gen-api                      # regenerate web-sdk API types from OpenAPI
just test-sandbox                 # isolate suites (needs isolate, cgroup v2)
just e2e-local                    # every e2e target (server and plugins) in-process on the mock sandbox
just check-all                    # the CI checks for Rust and JS
cd website && pnpm build          # docs site, English and zh-CN
```

### Infrastructure

```bash
docker compose up -d              # just up
docker compose down               # just down
```

`docker-compose.yaml` runs, bound to loopback:

- Postgres 17 on `127.0.0.1:5433`
- Redis 7 on `127.0.0.1:6379`
- SeaweedFS on `127.0.0.1:9333` (master) and `127.0.0.1:8333` (S3)

It needs no setup. The credentials default to the ones
`config/config.example.toml` uses, and `POSTGRES_USER`, `POSTGRES_PASSWORD`,
`POSTGRES_DB`, `BROCCOLI_DB_USER`, `BROCCOLI_DB_PASSWORD` and `REDIS_PASSWORD`
override them. The server logs in as the app role `broccoli`, a non-superuser
that owns the database and holds `CREATEROLE` (it provisions each plugin's own
role); the superuser only initializes the database:
`postgres://broccoli:broccoli_app_secret@localhost:5433/broccoli` and
`redis://:broccoli_redis_secret@localhost:6379`.

### Configuration

Settings are required (URLs, secrets), derived (pool sizes, the claim loop,
cookie security, log format) or advanced overrides with defaults, listed in
`release/docs/configuration-reference.md`. Do not add a key whose value can be
derived from the machine or the request; a removed key needs no shim, since the
binaries warn about every key they do not read.

## Architecture notes

### Backend

- `packages/server` is the axum server: handlers, the visibility kernel, the
  plugin host functions and the judging services.
- `packages/worker` consumes MQ tasks and operation tasks in a reconnect loop.
- A plugin's raw SQL (`host.db.*`) runs as that plugin's own database role, in
  its own schema, on its own pool (`packages/server/src/plugin_db`). Host tables
  are read-only to plugins, and content columns stay hidden unless the manifest
  declares a `[server.sql] read` scope. The app role provisions these roles, so
  it needs `CREATEROLE` but never superuser. Every database error a host
  function meets, the plugin's SQL or the host's own, and every one a dispatch's
  own statement meets, passes one outage rule (`host_funcs::host_db`): an outage
  fails the call as the database's and, under a dispatch, hands the attempt
  back; any other error is the statement's. Plugin SQL that cannot run names why
  by one mapping (`host_funcs::sql::Unanswered`): a lost database answers
  `DATABASE_UNAVAILABLE` (a hand-back, queued `OUTAGE_HANDBACK_DELAY` ahead; one
  probe on the host pool, `PluginSqlPools::confirmed`, tells a lost database
  from a plugin connection lost while the host answers, a restart, failover or
  reaper, which hands back too but only `LOSS_HANDBACKS` times per unit, counted
  on its row, since dynamic SQL can end its own backend past the guard that
  refuses backend signalling), a plugin SQL pool or permit with nothing free for
  a call that held none `DATABASE_BUSY` (contention:
  `DispatchFault::SqlContended` hands back only `CONTENTION_HANDBACKS` times per
  unit, counted on its row, then spends the submission's budget), a wait for a
  connection while the call holds one of its own the plugin's own error, a
  deadline cut `PLUGIN_UNAVAILABLE`.
- `packages/plugin-core` holds the plugin abstractions shared by the host:
  manifest parsing, the registry, instance pools, hooks, admission, config, i18n
  and the plugin HTTP proxy types.
- `packages/contestant-cli` and `packages/dev-cli` talk to the server through
  `packages/cli-core`. A request path names a contest or problem only by
  `broccoli_cli_core::ids::{ContestId, ProblemId}`, which come from the server's
  answers or from `broccoli_cli_core::resolve`, so text a user typed (a title, a
  label) never reaches a URL. Text a user typed reaches a request only as a
  query value (the contest search, `?search=`): the client percent-encodes every
  value (`ApiClient::get_query`), and the server matches it as data (an escaped
  `LIKE` pattern), never as a path, an id or a filter expression.
- `packages/server-sdk` and `packages/broccoli-types` are the plugin-facing Rust
  API: change them together with the host side they mirror.

### Frontend

- `packages/web` uses React 19, React Router 7 in framework mode (SPA,
  `ssr: false`) on Vite 8, Tailwind, TanStack Query, Monaco and Radix UI.
- Routing is file-system based through `@react-router/fs-routes`, with
  `packages/web/src/routes.ts` adding an explicit catch-all extension route.
- `packages/web-sdk` is a published TypeScript package built with `tsdown`; the
  web app and plugin frontends build against it.
- Unit tests are `*.test.ts` files run by `pnpm test` (`node --test` with type
  stripping), so a tested module may use the `@/` alias only in `import type`;
  runtime imports must be packages or relative `.ts` paths.

## Working rules

### Backend changes

- Keep handler flow consistent: docs, tracing, auth, validation, DB/business
  logic, response.
- Use the project's structured error patterns and treat error `code` values as
  API contracts.
- Every error code the host sends or records is a variant of
  `broccoli_api_types::error::HostCode`, and every language pack has an
  `apiError.<CODE>` text for it unless the variant is marked `generic`;
  `packages/api-types/tests/host_code_text.rs` fails otherwise.
- An outage of something a request needs answers a retryable 503 with
  `Retry-After` through one `AppError` variant per dependency
  (`DATABASE_UNAVAILABLE`, `QUEUE_UNAVAILABLE`, `STORAGE_UNAVAILABLE`), each
  decided by that dependency's one outage rule (`common::db::is_outage`,
  `common::redis_conn::is_outage`); an answer no retry changes stays a 500. The
  database's rule also says which outage it is (`common::db::outage`): a
  saturated pool, every connection in use, answers `DATABASE_BUSY`, not
  `DATABASE_UNAVAILABLE`, since the server is busy, not cut off. Every 503
  carries `Retry-After`: a disabled plugin or contest type (`PLUGIN_DISABLED`,
  `CONTEST_TYPE_DISABLED`) is one too, since what needs it is parked and serves
  once an administrator enables it (`DISABLED_RETRY_AFTER_SECS`). Per-address
  quotas admit while Redis is down, so an outage never locks a venue out.
- A per-address quota counts what abuse leaves behind, never what a venue does:
  failed sign-ins, not sign-ins; device codes left pending, not device codes
  requested. A venue shows the server one address for all its contestants.
- Prefer permission helpers instead of checking roles directly.
- Think about transaction boundaries before editing write paths.
- The schema changes only through versioned forward migrations in
  `packages/server/src/migration`: a schema change is a new `mNNNN_<what>`
  migration appended to `Migrator::migrations`, never an edit to a shipped one.
  Boot applies pending migrations under the boot lock and refuses a database a
  newer build migrated. The test
  `migration::tests::the_migrations_create_the_schema_the_code_expects` fails
  when the entities or the code-owned trigger DDL disagree with the migrated
  schema, and `a_database_the_released_build_ran_upgrades_to_this_build`
  migrates a database the released build ran, with its rows, through every
  pending migration: a migration brings existing rows to what it requires. Old
  replicas keep working against an additive migration (adding a table, a
  nullable or defaulted column, an index), so a release of only those rolls
  server by server; the shipped gateways pin each browser to one server by
  cookie, so it never loads one build's page with another's chunks. A release
  with any other migration (a drop, a rename, a type change, a tighter
  constraint) is upgraded with every server stopped before the first new one
  starts, and says so in `release/docs/upgrade.md`; there are no deployments to
  keep an old shape for, so no expand/contract.
- When changing plugin execution behavior, check both manifest-level permissions
  and host-side registration/resolution.
- A unit of work runs only while every plugin it needs has an enabled provider.
  It needs exactly the plugins it uses (`providers::Needs`, built by
  `PluginLifecycle::needs`): its contest type's plugin, its problem type's
  evaluator, its language's resolver, its checker format's checker only when the
  evaluator registered with `uses_checker`, and the language that checker
  compiles the problem's checker source in (its own role,
  `Provided::CheckerLanguage`), derived at need time, never stored, by one SQL
  expression (`providers::checker_language_sql`) from the stored source and the
  `checker_languages` its fleet-wide provider declares for a format its
  `checker_source` namespace lists in `compiles`, pinned to
  `broccoli_types::manifest::checker_language`, the rule the checker compiles
  by. A plugin a dispatch reaches for outside its needs stands, never hands
  back. Work that cannot run because one is disabled fleet-wide is parked, not
  failed: the claim, the system-error retry, the stuck detector and the
  overview's parked count read one predicate (`judging::Unit::runnable`, built
  on `providers::runnable`; `PluginLifecycle::closed_by` in Rust), the submit
  paths refuse it (`accepting_handler`), and it resumes when a provider is
  enabled. A replica takes a unit only when it has every key's fleet-wide
  provider loaded (`providers::runs_here`, local registrations from
  `Loaded::here`); taking lapsed or stuck work back to the queue
  (`reclaim_abandoned`) reads no local loads, so any live replica recovers a
  dead owner's work, and work no live replica can run waits parked, spending no
  retry. A provider enabled but loaded on no live replica parks the work the
  same way (`ClosedReason::NotLoaded`; the submit paths answer
  `PLUGIN_NOT_LOADED`), never another provider; only a key no enabled plugin
  provides is taken without its plugin, to stand as `NO_PROVIDER`. A plugin
  missing at dispatch while an enabled plugin provides the key hands the attempt
  back (`Dispatch::missing_plugin`). A new scan that hands out or retries
  judging work uses these predicates too. A judgement whose session the disable
  cut goes straight back to `Queued` (`judging::fail_dispatch`), never through
  `SystemError`, on every replica alike, since the decision reads the fleet-wide
  `plugin` table.
- A worker that lacks a platform tool takes no work
  (`HeartbeatPayload::accepts_work`): it stays live, its heartbeat lists what is
  missing, and while no live worker takes work the claim claims nothing
  (`ClaimPass::CANNOT_RUN`), so submissions wait `Queued` instead of failing. A
  missing tool is the worker's fault, a hand-back that spends no retry; work
  already dispatched when the last capable worker stops taking work is handed
  back under `NO_CAPABLE_WORKER`.
- Every judgement write a plugin makes goes through one rule,
  `judging::as_recorded`: the plugin's error code is recorded as
  `<plugin_id>.<CODE>`, a terminal write of an attempt the platform lost is
  fenced out, and a system error under a dispatch fault carries the fault's bare
  code. `SystemErrorClass` matches only bare host codes, so a plugin can never
  write a code that hands back or stands; a new host code stays bare.
- A judgement or code run goes to the plugin that provides its contest type as a
  `services::judging::Dispatch`, which that call, its nested calls and the
  detached sessions it starts carry in their call locals. Every plugin write to
  a unit passes `Dispatch::owned` (the owning plugin, the dispatched unit)
  before the database fence sees it. A unit is live from its claim
  (`judging::LiveDispatches::enter`, before its dispatch can wait) while its
  entry or any clone of the dispatch built from it exists, and the lease refresh
  keeps only live units' leases, so work a server owns but lost lapses and is
  stolen.
- A failure every attempt would repeat stands: its `DispatchFault` classes as
  standing (a problem's checker or its own program failing, `CHECKER_FAILED`,
  `PROBLEM_FAILED`; a key no enabled plugin provides, `NO_PROVIDER`), and the
  system-error retry never re-judges it. An evaluator reports a problem's
  failure generically, in `TestCaseVerdict::problem_failure`; the host never
  reads a plugin's verdict for it. A system error the retry may still take back
  is not shown: the submission and its judgement history show the attempt in
  flight until the retry decides.
- Unloading a plugin retires its instance pool (`plugin_core::pool::Liveness`)
  and every pool a reload replaced that a call still runs on
  (`PluginEntry::succeed`): a call already running on a retired instance is
  refused at its next host function (`plugin_core::executor::instance_retired`),
  so nothing an unloaded plugin does lands. A registry entry is replaced only
  through `succeed` (the reload took) or `discard` (it did not).
- What a plugin says to a client passes `services::plugin_output`: its codes go
  out as `<plugin_id>.<CODE>` (`plugin_code`), its refusals only with a
  client-error status the host allows, and a route answers only a status and a
  JSON body, so the host writes every header (no cookie, redirect or page from a
  plugin). A plugin never speaks as the host or as another plugin.
- Several plugins may provide one key (a contest type, a problem type, a checker
  format, a language). `registry::Providers` keeps every registration. Judging
  work resolves a key to its fleet-wide provider, the enabled plugin providing
  it whose id sorts first (`PluginLifecycle::provider`, `providers::provider` in
  SQL), through `providers::resolve`, so every replica runs a key on the same
  plugin and a replica that lacks that plugin never falls back to another.
  Register and resolve through these, never through a map of your own.
- A server is ready (`/readyz`, the probe the shipped gateways health-check) by
  one decision over the fleet, `fleet_decision::Decision`, over each live
  server's latest report (`plugin_fleet::live_loaded`, live within the one
  window `plugin_fleet::LIVE_WINDOW_SECS`): a server serves a plugin only in its
  published version (`loaded`, not an outdated or mismatched copy), its absence
  counts only once it has applied the plugin's newest publish, and it is unready
  while it lacks an enabled plugin another server serves; when that leaves none
  ready, the one serving the most plugins, then the least id, stays ready.
  Admission reads the same decision (`PluginLifecycle::outage`):
  `PLUGIN_NOT_LOADED_HERE` only while a ready server serves the plugin,
  `PLUGIN_UNAVAILABLE` while a server is still applying its newest publish,
  `PLUGIN_SERVED_UNREADY` while only unready servers serve it, the fleet's
  `PLUGIN_NOT_LOADED` while none does; every path that needs a plugin here asks
  `PluginLifecycle::served_here`; the admin system overview shows each server's
  verdict, what it lacks, and a mixed fleet as misconfigured; `/readyz` names no
  plugin. `/livez` is liveness and `/healthz` the deep check for monitoring; no
  gateway probe makes a dependency call.
- Every submit path (practice and contest submissions, code runs) accepts work
  through one rule, `plugin_lifecycle::accepting_handler`, which refuses a
  contest type no provider can judge now; a new submit path calls it too.
- Everything judging reads of a problem (test cases, limits, type, checker
  format, additional files, its default contest type, its contests and their
  types, and the configs of every namespace a manifest marks `judging_input` at
  the problem, contest problem and contest scopes) is versioned as one in
  `problem.inputs_version`, counted by database triggers
  (`services::judging::inputs`), never by a write path: a new input table gets
  the trigger. A plugin-scope judging-input config moves its plugin's
  `inputs_epoch` instead, recorded per judgement for the plugins that judge it
  (`plugin_epochs`). A namespace judging reads is marked `judging_input`, or its
  changes count nothing; what a manifest declares is recorded in `governs` at
  registration and at every publish (`record_declared`, `publish`). The dispatch
  stamps the version and epochs it read the inputs at on the judgement; applying
  a judgement of another version needs `force` and marks it
  `judged_on_earlier_inputs`.
- A change to a problem's test data goes through
  `services::test_data::TestDataEdit`, whose commit checks the problem's stored
  configs against the data as the change leaves it and refuses a change that
  breaks one with 409 `CONFIG_WOULD_BREAK` unless the request says `force=true`.
  The problem's `config_issues` flag, which judging copies onto every judgement
  it claims, is kept by `services::config_issues`: a new path that changes what
  a stored config is checked against (test data, a plugin, a contest- or
  plugin-scope config) rechecks it there, after it commits and off the judging
  path.
- Every write or delete of a stored plugin config, an admin's, a plugin's
  (`config_set`) or the host's own as a problem or contest goes, goes through
  `services::plugin_config` (`write_config`, `delete_config*`): a write passes
  the namespace's schema and `validate` function before it is stored, and each
  returns the `ConfigChange` that rechecks the `config_issues` flags it reaches
  once it commits. Only a bundle import writes the table in bulk; the server's
  next start rechecks what it restored.
- A plugin route declares its access in `plugin.toml` (`access`, `permission`,
  `contest`, `problem`); the proxy resolves the route's contest or problem
  through the visibility kernel and checks the token's freshness before the
  plugin runs, so a handler reads `req.contest()` / `req.problem_id()` instead
  of checking access itself.
- A plugin's own words reach the UI in the user's language through its pack: a
  `validate` refusal carries a key under the plugin's id (`ioi.config.…`) with
  its params, and the host drops any other key so the message shows.
- The host owns no plugin's records: what it stores or serves for plugins it
  finds through a manifest declaration (for example the problem-scoped config
  namespace a checker plugin marks `checker_source`), never through a plugin id.

### Frontend changes

- Keep changes aligned with the existing React Router 7 file-based structure.
- Do not describe the frontend as "plain Vite React" in docs or code comments;
  this package uses React Router's framework tooling on top of Vite.
- Preserve the existing Tailwind/Radix/component patterns already in
  `packages/web`.

#### Layout for real data

Every page and plugin page is designed for a contest of 500 contestants, 50
problems and thousands of submissions, not for the three rows of a demo.

- **Design from the user's flow, not as a stack of cards.** Decide what the
  person on the page is trying to do (find one record, triage a queue, compare
  rows, act on many at once) and pick the shape that serves it: a dense table,
  list + detail, tabs, or compact rows that expand. A column of cards that each
  take a screen's height is not a layout.
- **At most one dynamic list per view.** A list that can grow (records,
  findings, history, results) is the one long thing on its page, tab or pane. A
  second one goes in its own tab, a list + detail pane, or its own page, never
  stacked below the first.
- **A list the data model leaves unbounded pages on the server** (records,
  submissions, judgements, test cases). Use `useServerTable` from
  `@broccoli/web-sdk/hooks` with `DataTable`, or `PaginatedList` with the
  response's `pagination` (both from `@broccoli/web-sdk/ui`), and a search or
  filter where people look for one record. Never fetch everything and page it in
  the browser, and never cap a fetch.
- **A list bounded by one record that can still run long** (a record's findings,
  a config's errors, a result's refused names) shows its first items with
  `ShowMoreList` / `useShowMore` from `@broccoli/web-sdk/ui`, or sits in a
  capped-height scroll area.
- **Name records, never ids.** Show a problem by its title and label, a contest
  by its title, a user by their name, in filters and pickers too.
- **Write UI text the way a mature product does.** Labels over sentences, and no
  paragraph that restates what the page or a control already shows. Keep text
  that genuinely helps: a consequence the person cannot see (what a bulk delete
  keeps, that a change applies to every server), a format they must follow, or
  what to do next. That is a judgement for each line, not a rule to strip
  everything; when in doubt, ask whether a first-time setter would miss it.
  Longer explanations belong in the docs site. An empty state or an error says
  what happened and what to do in one short line.
- **No decoration that only says "this is a page".** A page title is plain text
  through `PageLayout`, with no icon beside it (the sidebar already names the
  page) and no subtitle that restates the title ("Manage users", "Every
  submission across the platform"). `PageLayout`'s `leading` slot is for a
  control, such as a back link. No icon in a tinted circle or square above a
  heading, no hero blurb, no card whose only job is to hold one line of text,
  and no card inside a card or dialog.
- **Dense by default.** A list is rows, not a grid of cards: a bordered `ul`
  with `divide-y` and `px-3 py-2` rows, or a table with `py-2` cells. A row fits
  on one line where it can (a name and its username side by side, not stacked).
  Counters are one strip of compact cells (`text-xs` label, `text-lg` value),
  not a row of tall cards with icons. Section headings inside a page are
  `text-sm font-semibold`; spacing between blocks is `gap-4`, never a stacked
  `mb-4` on top of a parent's gap. A dialog that holds a long table is wide
  enough (`max-w-5xl`) that its cells do not wrap.
- **Chinese reads as written by a native speaker, not translated.** Write zh-CN
  for a Chinese competitive-programming audience in natural Simplified Chinese,
  with the terms 洛谷, Codeforces 中文站 and OI use
  (题目, 测试点, 评测, 提交记录, 排行榜, 封榜, 选手, 子任务, 交互库, 特判/检查器),
  not a word-for-word rendering of the English. Shorter is better; match the
  tone of the English, not its sentence structure.
- **Chinese is typeset, not just translated.** The web SDK's base CSS strips
  letter-spacing and caps styling from Chinese text, lifts anything under 12px
  to 12px, drops fake italics and caps bold at 600. Don't fight it: no
  `tracking-*` or `uppercase` to make a label look like a label in Chinese, and
  no text under 12px for anything a contestant must read. Hierarchy comes from
  size and colour; most Chinese system faces have only a regular and a bold
  weight, so `font-medium` on Han text renders regular.
- **Things that stack get a gap.** Two bordered blocks that sit one above the
  other are siblings in a `space-y-*` or `gap-*` parent, never touching. A
  filter or button sizes to its label (`w-auto`, with a `max-w-*` cap) rather
  than a fixed width that cuts the label off with "…".
- **Check it at size, in both languages, on a phone.** Before calling UI done,
  look at it with long data (hundreds of rows, long names), in English and
  Chinese, at phone width, and as each role that sees it.

### SDK and API surface changes

- If you change server request/response shapes, check whether
  `packages/server-sdk` and `packages/web-sdk` need to move with them. A type a
  Rust client reads belongs in `packages/api-types`, never in a client-side
  copy. Run `just gen-api` to regenerate the web SDK's API types.
- Be careful with exported package entrypoints in `packages/web-sdk`, since its
  `package.json` exposes multiple subpaths, and plugin bundles resolve them
  through `SDK_SHARED_DEPS` in `packages/web/plugins/shared-deps.ts`.

### Duplication discipline

The duplication that drifts is the deliberate copy: a block copied from a file
the author knew about. Two copies of a table can rank the same value differently
on host and guest and nothing notices. Rules:

- Rule of three: when you are about to write the third copy of a pattern,
  extract it instead. If a boundary blocks extraction (WASM guest vs host,
  cargo's per-tree test binaries), say so in a comment at the copy site and add
  the pair to `docs/plans/dedup-backlog.md`.
- Never copy a block of ~20+ lines between files without either extracting it or
  leaving a comment that links the copies and an entry in the dedup backlog.
- Before adding a helper, grep for an existing one. Reviewers flag hand-rolled
  duplicates of shared utilities as blocking findings.
- Cross-boundary mirrors (guest SDK vs host) live in `broccoli-types` when
  possible. If a verbatim mirror is unavoidable, both sides carry a drift-pin
  test the way `broccoli_api_types::status` pins its severity table to
  `broccoli_types::types::Verdict`.

## Testing guidance

### Where tests live

- The core (`packages/`) tests only contracts, with no plugin or with the
  generic fixture plugins under `packages/server/tests/fixtures*`. It never
  names a shipped plugin or relies on one's semantics: the `repo-guards` guard
  `core_names_no_plugin` fails on any Rust source or manifest under `packages/`
  that names one (the names come from `plugins/*/plugin.toml`), with a short
  `ALLOWED` list of files and reasons.
- A plugin's host-side tests (a server booted with it, through the API) live
  beside it in `plugins/<plugin>/e2e`, a native crate in the root workspace that
  depends on `test-support`; `plugins/e2e-support` holds the shipped judging
  stack (`stack()`, `stack_with(..)`) those crates boot with. Its unit tests
  stay in the plugin crate (`just test-plugins`). `cargo test --workspace` runs
  every e2e crate; CI runs them in a few shards, dealt by
  `scripts/plugin-e2e-crates.sh`, and the `#[ignore]`d tests that judge real
  programs run on isolate in the sandbox job (`just test-sandbox`). That job
  runs every `#[ignore]`d test of an `e2e` target, so a load measurement that
  needs no isolate goes in a test target of its own
  (`plugins/balloons/e2e/tests/rush.rs`), which `load-tests.yml` runs nightly
  and no pull request waits for.
- The stress test's workloads are data: a scenario directory
  (`packages/stress-test/scenarios/ab` is the built-in one, embedded in the
  binary; `--scenario <dir>` runs another). Contest and problem types come from
  the run's flags, the scenario or the server's registries, never from a name in
  the code.

- Run the narrowest relevant command first: `cargo test -p <crate>`, or one test
  file with `cargo test -p server --test integration <name>`.
- Server tests start Postgres and Redis through testcontainers, so they need
  Docker; plugin-loading tests need `just build-plugins` first. The e2e harness
  and the worker's sandbox suites build the worker's platform tools
  (`broccoli-compare`, `broccoli-source-guard`) into `target/test-tools`
  themselves (`common::test_util::platform_tools_build_dir`), so
  `E2E_SANDBOX_BACKEND=mock` is all a mock run needs. Left unset, it selects
  isolate on Linux; on isolate in a container the in-process workers refuse to
  start unless `BROCCOLI__WORKER__BOX_ID_LOCK_DIR` names a directory mounted
  into every container on the host that judges on isolate
  (`broccoli-isolate-suites`). A submission reads `Judged` before its
  after-judging hooks run, so an e2e test that counts or inspects what judging
  did, its hooks' effects included, waits for `E2eTestApp::judging_idle`, which
  completes once every judging session and contest submission call on the server
  has finalized and run its hooks; `pause_worker` holds operations queued, and
  `reconcile_plugins` applies a change another replica published.
- Release shell tests (`release/test`, `release/*/test`) put `release/test/bin`
  first on `PATH`: its `docker` answers an image's `--node-id` question and
  passes everything else to the real engine.
- For frontend changes, run `pnpm lint`, `pnpm test` and the affected package's
  build or `pnpm typecheck`.
- For plugin changes, run `just test-plugins` (or
  `just test-plugin plugins/<name>`) and `just clippy-plugins`.
- For docs changes, run `cd website && pnpm build`; it fails on broken links in
  either locale.
- Guards: `cargo test -p repo-guards` (seconds), `pnpm lint`.
- Before pushing, run what CI runs: `just check-all`, plus `cargo fmt` and
  `cargo doc` as above.

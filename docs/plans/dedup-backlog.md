# Dedup backlog

Known copy pairs that stay in place because extracting them is not worth it yet.
Each entry names both copies and what would make extraction worthwhile. When you
touch one of these areas, extract instead of adding a third copy. When you leave
a cross-file copy in place, add it here (see the duplication rules in
`AGENTS.md`).

## Server test fixtures

`packages/test-support` holds the infrastructure both server test harnesses
share: the per-process Postgres and Redis containers, the migrated and seeded
template database, per-test database cloning (`create_test_database`), pool
teardown and `TestResponse`. The app fixtures themselves are parallel: `TestApp`
(`packages/server/tests/integration/common/mod.rs`) and `E2eTestApp`
(`packages/server/tests/e2e/common/mod.rs`) each build an `AppConfig` and
`AppState` and carry near-identical request helpers and user and role seeding
methods (`create_user_with_role`, `create_user_with_permissions`, ...).

They stay apart because they wire up different things: the e2e fixture adds
Redis, the MQ and an in-process worker. To extract, move the seeding helpers to
`test-support` as free functions over `&DatabaseConnection` and have both
fixtures delegate.

## API-client re-authentication

Both Rust clients read and write the wire types from `packages/api-types`
(`broccoli-api-types`), so no request or response shape is duplicated. The "on
401, re-authenticate once and resend" loop is parallel: `Client::authorized` in
`packages/cli-core/src/client.rs` (sync, ureq) and `send_request_with_retry` in
`packages/stress-test/src/client.rs` (async, reqwest). The re-authentication
differs: cli-core asks its `Session` (`packages/cli-core/src/session.rs`) to
rotate a refresh token through `/auth/cli-refresh` under a cross-process file
lock, while stress-test logs in again with a username and password. Sharing the
loop across a sync and an async HTTP stack needs a trait heavier than the ten
lines it replaces. Extract it if both clients move to one HTTP stack or one auth
flow.

## The `sandbox` config namespace schema

`broccoli_server_sdk::evaluator::SandboxConfig` reads the plugin-scope `sandbox`
namespace and owns every rule built on it (compile and run limits, the compile
step, the result timeout). The namespace's schema, its defaults and bounds, is
declared twice: in `plugins/batch-evaluator/plugin.toml` and in
`plugins/communication-evaluator/plugin.toml`, because a manifest declares only
its own plugin's namespaces. The two differ on purpose only in their defaults
(the interactive evaluator's wall-time multiplier is larger). Extract it if
manifests gain a way to declare a namespace from a shared schema.

## Codelink bracket rules in the staff frontend

`plugins/codelink-bracket/frontend/src/lib/setup.ts` repeats the server's
`validate_setup` (`plugins/codelink-bracket/src/setup.rs`) so the setup form can
say what is wrong before it submits, and
`plugins/codelink-bracket/frontend/src/lib/presentation.ts` repeats the server's
current-game visibility so the view changes the moment a game starts. The server
stays the authority for both; a drift shows a wrong hint or a late transition,
never a wrong result. They stay apart because the rules are Rust in the WASM
backend and TypeScript in the frontend. Extract when the plugin's route can
answer a dry-run validation (`?dry_run=true`) the form calls instead, or pin
each copy with a shared fixture table both test suites read.

## Contest participants in the board plugins

The query that reads a contest's participants with their usernames and display
names (`contest_user` joined with `user`) is written three times:
`load_participants` in `plugins/ioi/src/api.rs` and in `plugins/icpc/src/lib.rs`
(registration order, optionally only one user, for a board restricted to the
viewer's own row), and inline in `handle_standings` in
`plugins/codelink-qualifier/src/api.rs` (user id order, every participant).
Plugins depend only on the SDK, so the shared home is
`broccoli_server_sdk::contest`, beside `contest::problems`. Extract it there,
taking the order and the optional user, when any of the three changes, or before
a fourth plugin reads participants.

## When a staff alert is news

The server (`services::ops_alerts::news`, for the alert channels it pushes to)
and each staff browser (`newAlerts` in
`packages/web/src/features/ops/alerts.ts`, for the tone and the desktop
notification) tell news by one rule: an alert raised, turned critical, or with a
later `newest_at`. The browser keeps what it saw per tab and the server per
fleet, across the Rust and TypeScript boundary, so each side has its copy,
pinned by `news_is_a_new_kind_an_escalation_or_something_sent_since` and the web
test `another question or report is news while its alert stands`. Extract it if
the server starts marking news itself (a per-alert sequence number the browser
compares).

## The key two spellings of one desk share

The server (`desk_key` in `packages/server/src/models/contest.rs`, for the
conflicts the seating read names) and the browser (`deskKey` in
`packages/web/src/features/admin/seat-plan.ts`, for a sheet not yet imported and
the seat chart) fold a room or seat label by one rule, so `A1`, `A01`, `A-1` and
full-width `Ａ１` are one desk to both. The rule crosses the Rust and TypeScript
boundary, so each side has its copy, pinned to the same vectors by
`two_spellings_of_one_desk_share_a_key` and the web test
`two spellings of one desk share a key`. Extract it if the browser starts
sending a sheet to the server for its preview.

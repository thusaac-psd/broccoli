# Server

The axum API server: handlers, the visibility kernel, the plugin host functions
and the judging services. Read
[src/services/judging/AGENTS.md](src/services/judging/AGENTS.md) before changing
anything that claims, dispatches, retries, rejudges or records work, wherever
the code sits.

## Handlers and errors

- Keep handler flow consistent: docs, tracing, auth, validation, DB/business
  logic, response.
- Use the project's structured error patterns and treat error `code` values as
  API contracts.
- Every error code the host sends or records is a variant of
  `broccoli_api_types::error::HostCode`, and every language pack has an
  `apiError.<CODE>` text for it unless the variant is marked `generic`;
  `packages/api-types/tests/host_code_text.rs` fails otherwise.
- Prefer permission helpers instead of checking roles directly.
- Think about transaction boundaries before editing write paths.

### Outages

- An outage of something a request needs answers a retryable 503 with
  `Retry-After` through one `AppError` variant per dependency
  (`DATABASE_UNAVAILABLE`, `QUEUE_UNAVAILABLE`, `STORAGE_UNAVAILABLE`), each
  decided by that dependency's one outage rule (`common::db::is_outage`,
  `common::redis_conn::is_outage`); an answer no retry changes stays a 500.
- The database's rule also says which outage it is (`common::db::outage`): a
  saturated pool, every connection in use, answers `DATABASE_BUSY`, not
  `DATABASE_UNAVAILABLE`, since the server is busy, not cut off.
- Every 503 carries `Retry-After`: a disabled plugin or contest type
  (`PLUGIN_DISABLED`, `CONTEST_TYPE_DISABLED`) is one too, since what needs it
  is parked and serves once an administrator enables it
  (`DISABLED_RETRY_AFTER_SECS`).
- Per-address quotas admit while Redis is down, so an outage never locks a venue
  out.

### Per-address quotas

- A per-address quota counts what abuse leaves behind, never what a venue does:
  failed sign-ins, not sign-ins; device codes left pending, not device codes
  requested.
- A venue shows the server one address for all its contestants.

## Schema and migrations

- The schema changes only through versioned forward migrations in
  `packages/server/src/migration`: a schema change is a new `mNNNN_<what>`
  migration appended to `Migrator::migrations`, never an edit to a shipped one.
- Boot applies pending migrations under the boot lock and refuses a database a
  newer build migrated.
- The test `migration::tests::the_migrations_create_the_schema_the_code_expects`
  fails when the entities or the code-owned trigger DDL disagree with the
  migrated schema, and
  `a_database_the_released_build_ran_upgrades_to_this_build` migrates a database
  the released build ran, with its rows, through every pending migration: a
  migration brings existing rows to what it requires.
- Old replicas keep working against an additive migration (adding a table, a
  nullable or defaulted column, an index), so a release of only those rolls
  server by server; the shipped gateways pin each browser to one server by
  cookie, so it never loads one build's page with another's chunks.
- A release with any other migration (a drop, a rename, a type change, a tighter
  constraint) is upgraded with every server stopped before the first new one
  starts, and says so in `release/docs/upgrade.md`; there are no deployments to
  keep an old shape for, so no expand/contract.

## Plugins on the host side

- When changing plugin execution behavior, check both manifest-level permissions
  and host-side registration/resolution.
- What a plugin says to a client passes `services::plugin_output`: its codes go
  out as `<plugin_id>.<CODE>` (`plugin_code`), its refusals only with a
  client-error status the host allows, and a route answers only a status and a
  JSON body, so the host writes every header (no cookie, redirect or page from a
  plugin). A plugin never speaks as the host or as another plugin.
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

### Plugin SQL

- A plugin's raw SQL (`host.db.*`) runs as that plugin's own database role, in
  its own schema, on its own pool (`packages/server/src/plugin_db`).
- Host tables are read-only to plugins, and content columns stay hidden unless
  the manifest declares a `[server.sql] read` scope.
- The app role provisions these roles, so it needs `CREATEROLE` but never
  superuser.
- Every database error a host function meets, the plugin's SQL or the host's
  own, and every one a dispatch's own statement meets, passes one outage rule
  (`host_funcs::host_db`): an outage fails the call as the database's and, under
  a dispatch, hands the attempt back; any other error is the statement's.
- Plugin SQL that cannot run names why by one mapping
  (`host_funcs::sql::Unanswered`): a lost database answers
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

### Plugin configs

- Every write or delete of a stored plugin config, an admin's, a plugin's
  (`config_set`) or the host's own as a problem or contest goes, goes through
  `services::plugin_config` (`write_config`, `delete_config*`): a write passes
  the namespace's schema and `validate` function before it is stored, and each
  returns the `ConfigChange` that rechecks the `config_issues` flags it reaches
  once it commits.
- Only a bundle import writes the table in bulk; the server's next start
  rechecks what it restored.

### Problem test data

- A change to a problem's test data goes through
  `services::test_data::TestDataEdit`, whose commit checks the problem's stored
  configs against the data as the change leaves it and refuses a change that
  breaks one with 409 `CONFIG_WOULD_BREAK` unless the request says `force=true`.
- The problem's `config_issues` flag, which judging copies onto every judgement
  it claims, is kept by `services::config_issues`: a new path that changes what
  a stored config is checked against (test data, a plugin, a contest- or
  plugin-scope config) rechecks it there, after it commits and off the judging
  path.

### Readiness of a fleet

- A server is ready (`/readyz`, the probe the shipped gateways health-check) by
  one decision over the fleet, `fleet_decision::Decision`, over each live
  server's latest report (`plugin_fleet::live_loaded`, live within the one
  window `plugin_fleet::LIVE_WINDOW_SECS`): a server serves a plugin only in its
  published version (`loaded`, not an outdated or mismatched copy), its absence
  counts only once it has applied the plugin's newest publish, and it is unready
  while it lacks an enabled plugin another server serves; when that leaves none
  ready, the one serving the most plugins, then the least id, stays ready.
- Admission reads the same decision (`PluginLifecycle::outage`):
  `PLUGIN_NOT_LOADED_HERE` only while a ready server serves the plugin,
  `PLUGIN_UNAVAILABLE` while a server is still applying its newest publish,
  `PLUGIN_SERVED_UNREADY` while only unready servers serve it, the fleet's
  `PLUGIN_NOT_LOADED` while none does; every path that needs a plugin here asks
  `PluginLifecycle::served_here`; the admin system overview shows each server's
  verdict, what it lacks, and a mixed fleet as misconfigured; `/readyz` names no
  plugin.
- `/livez` is liveness and `/healthz` the deep check for monitoring; no gateway
  probe makes a dependency call.

## Response shapes

- If you change server request/response shapes, check whether
  `packages/server-sdk` and `packages/web-sdk` need to move with them. A type a
  Rust client reads belongs in `packages/api-types`, never in a client-side
  copy. Run `just gen-api` to regenerate the web SDK's API types and limits.
- A limit the browser checks too (a length, a count, a size) is a Rust constant
  listed in `src/limits.rs`, and the browser reads it from `API_LIMITS` in
  `@broccoli/web-sdk/api`. Never write the number in TypeScript.

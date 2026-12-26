# Judging

How a unit of work (a judgement or a code run) is claimed, dispatched, handed
back, retried and written. The rules hold wherever that happens: this directory,
`src/dispatcher`, `src/consumers`, `src/providers.rs`, `src/registry.rs`,
`src/plugin_lifecycle.rs` and `src/host_funcs`.

A change here is load-tested (the `broccoli-load-test` skill) and run on the
real sandbox (`broccoli-isolate-suites`).

## What work needs, and when it waits

### Needs and providers

- A unit of work runs only while every plugin it needs has an enabled provider.
- It needs exactly the plugins it uses (`providers::Needs`, built by
  `PluginLifecycle::needs`): its contest type's plugin, its problem type's
  evaluator, its language's resolver, its checker format's checker only when the
  evaluator registered with `uses_checker`, and the language that checker
  compiles the problem's checker source in (its own role,
  `Provided::CheckerLanguage`), derived at need time, never stored, by one SQL
  expression (`providers::checker_language_sql`) from the stored source and the
  `checker_languages` its fleet-wide provider declares for a format its
  `checker_source` namespace lists in `compiles`, pinned to
  `broccoli_types::manifest::checker_language`, the rule the checker compiles
  by.
- A plugin a dispatch reaches for outside its needs stands, never hands back.
- Work that cannot run because one is disabled fleet-wide is parked, not failed:
  the claim, the system-error retry, the stuck detector and the overview's
  parked count read one predicate (`judging::Unit::runnable`, built on
  `providers::runnable`; `PluginLifecycle::closed_by` in Rust), the submit paths
  refuse it (`accepting_handler`), and it resumes when a provider is enabled.
- A replica takes a unit only when it has every key's fleet-wide provider loaded
  (`providers::runs_here`, local registrations from `Loaded::here`); taking
  lapsed or stuck work back to the queue (`reclaim_abandoned`) reads no local
  loads, so any live replica recovers a dead owner's work, and work no live
  replica can run waits parked, spending no retry.
- A provider enabled but loaded on no live replica parks the work the same way
  (`ClosedReason::NotLoaded`; the submit paths answer `PLUGIN_NOT_LOADED`),
  never another provider; only a key no enabled plugin provides is taken without
  its plugin, to stand as `NO_PROVIDER`.
- A plugin missing at dispatch while an enabled plugin provides the key hands
  the attempt back (`Dispatch::missing_plugin`).
- A new scan that hands out or retries judging work uses these predicates too.
- A judgement whose session the disable cut goes straight back to `Queued`
  (`judging::fail_dispatch`), never through `SystemError`, on every replica
  alike, since the decision reads the fleet-wide `plugin` table.

### One provider per key

- Several plugins may provide one key (a contest type, a problem type, a checker
  format, a language).
- `registry::Providers` keeps every registration.
- Judging work resolves a key to its fleet-wide provider, the enabled plugin
  providing it whose id sorts first (`PluginLifecycle::provider`,
  `providers::provider` in SQL), through `providers::resolve`, so every replica
  runs a key on the same plugin and a replica that lacks that plugin never falls
  back to another.
- Register and resolve through these, never through a map of your own.

### Submit paths

- Every submit path (practice and contest submissions, code runs) accepts work
  through one rule, `plugin_lifecycle::accepting_handler`, which refuses a
  contest type no provider can judge now; a new submit path calls it too.

### Workers that cannot run work

- A worker that lacks a platform tool takes no work
  (`HeartbeatPayload::accepts_work`): it stays live, its heartbeat lists what is
  missing, and while no live worker takes work the claim claims nothing
  (`ClaimPass::CANNOT_RUN`), so submissions wait `Queued` instead of failing.
- A missing tool is the worker's fault, a hand-back that spends no retry; work
  already dispatched when the last capable worker stops taking work is handed
  back under `NO_CAPABLE_WORKER`.

## Owning and writing a judgement

### Dispatch and lease

- A judgement or code run goes to the plugin that provides its contest type as a
  `services::judging::Dispatch`, which that call, its nested calls and the
  detached sessions it starts carry in their call locals.
- Every plugin write to a unit passes `Dispatch::owned` (the owning plugin, the
  dispatched unit) before the database fence sees it.
- A unit is live from its claim (`judging::LiveDispatches::enter`, before its
  dispatch can wait) while its entry or any clone of the dispatch built from it
  exists, and the lease refresh keeps only live units' leases, so work a server
  owns but lost lapses and is stolen.
- A live unit that makes no progress for `dlq.max_idle_secs` loses its lease
  too. Its age says nothing. Report progress (`judging::Progress`) where an
  operation starts or ends, and hold its `wait()` guard wherever work waits its
  turn behind other work: waiting is never idle. It is kept in memory, so
  progress costs no database write.
- A transition that reads a judgement to decide on it first locks the submission
  in a statement of its own (`lock_submission_of`): a statement that waits for a
  lock reads again only the row it locked.

### Recording

- Every judgement write a plugin makes goes through one rule,
  `judging::as_recorded`: the plugin's error code is recorded as
  `<plugin_id>.<CODE>`, a terminal write of an attempt the platform lost is
  fenced out, and a system error under a dispatch fault carries the fault's bare
  code.
- `SystemErrorClass` matches only bare host codes, so a plugin can never write a
  code that hands back or stands; a new host code stays bare.

### Failures that stand

- A failure every attempt would repeat stands: its `DispatchFault` classes as
  standing (a problem's checker or its own program failing, `CHECKER_FAILED`,
  `PROBLEM_FAILED`; a key no enabled plugin provides, `NO_PROVIDER`), and the
  system-error retry never re-judges it.
- An evaluator reports a problem's failure generically, in
  `TestCaseVerdict::problem_failure`; the host never reads a plugin's verdict
  for it.
- A system error the retry may still take back is not shown: the submission and
  its judgement history show the attempt in flight until the retry decides
  (`retry_undecided`). Until then a replacement is neither applied nor
  discarded.
- A system error someone applies (`apply_judgement`) stands: they chose it as
  the result, so it shows at once and the retry leaves it alone.

### Retired plugin instances

- Unloading a plugin retires its instance pool (`plugin_core::pool::Liveness`)
  and every pool a reload replaced that a call still runs on
  (`PluginEntry::succeed`): a call already running on a retired instance is
  refused at its next host function (`plugin_core::executor::instance_retired`),
  so nothing an unloaded plugin does lands.
- A registry entry is replaced only through `succeed` (the reload took) or
  `discard` (it did not).

## Inputs and their version

- Everything judging reads of a problem (test cases, limits, type, checker
  format, additional files, its default contest type, its contests and their
  types, and the configs of every namespace a manifest marks `judging_input` at
  the problem, contest problem and contest scopes) is versioned as one in
  `problem.inputs_version`, counted by database triggers
  (`services::judging::inputs`), never by a write path: a new input table gets
  the trigger.
- A plugin-scope judging-input config moves its plugin's `inputs_epoch` instead,
  recorded per judgement for the plugins that judge it (`plugin_epochs`).
- A namespace judging reads is marked `judging_input`, or its changes count
  nothing; what a manifest declares is recorded in `governs` at registration and
  at every publish (`record_declared`, `publish`).
- The dispatch stamps the version and epochs it read the inputs at on the
  judgement; applying a judgement of another version needs `force` and marks it
  `judged_on_earlier_inputs`.

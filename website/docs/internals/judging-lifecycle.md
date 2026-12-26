---
title: Judging lifecycle
sidebar_label: Judging lifecycle
sidebar_position: 2
---

# Judging lifecycle

Every state change of a submission, its judgements and a code run goes
through one module, `packages/server/src/services/judging/`. Code outside it
reads these rows but never writes their status, epoch, owner, lease or retry
counters.

## The dispatch unit

The dispatcher judges two kinds of rows: a `submission_judgement` and a
`code_run`. A submission is never dispatched itself. `create_submission`
inserts it together with its first judgement, so every submission has a
current judgement from the moment it exists.

| Transition | From | To | Writer |
| --- | --- | --- | --- |
| claim | `Queued` | `Pending`, owned, lease stamped | claim fiber |
| progress | in flight | `Compiling`, `Running` | plugin (`host.submission.update`, `host.code_run.update`) |
| finish | in flight | `Judged`, `CompilationError` (finalized) | plugin |
| fail | in flight | `SystemError` (finalized) | dispatch, an ended judging session (`fail_dispatch`) |
| requeue | in flight | `Queued`, new epoch, no owner | `release_leases`, `reclaim_abandoned` |
| exhaust | in flight | `SystemError` (finalized), dead-lettered | `reclaim_abandoned` |
| system-error retry | finalized `SystemError` that does not stand, current | `Queued`, new epoch | `retry_system_errors` |
| confirm | finalized `SystemError` that does not stand, current, budget spent | stands, shown on the submission | `retry_system_errors` |
| apply when final | finalized replacement of a shown result | current, shown on the submission | `apply_when_final` |

Only the claim fiber moves work into flight, so the in-flight cap and
dispatcher admission apply to first dispatches and retries alike. Every
recovery is a requeue:

- a server requeues its own in-flight work at boot and on graceful shutdown,
  without spending a retry (`release_leases`);
- the lease steal requeues work whose lease lapsed for `lease_ttl_secs`, and
  the stuck-job detector requeues work with no heartbeat for
  `stuck_job_timeout_secs` (`reclaim_abandoned`);
- the SystemError-retry reaper requeues a current judgement that finalized as
  a `SystemError` that does not stand (`retry_system_errors`).

One lease-steal or stuck-job scan takes over everything it selects: it works
in transactions of `steal_batch_size` rows (256 for the detector) and repeats
them until one comes back short, so a dead server's whole in-flight set is
requeued within one scan interval however large it is. Any live replica takes
lapsed work back, whatever it has loaded: requeuing runs nothing, and the
claim leaves the work to a replica that runs it. Work whose dead owner was the
only replica with its provider loaded is therefore recovered too: its
provider is loaded on no live replica, so it is handed back spending no
dispatch retry and waits parked (`parked_by`, `reason: not_loaded`) until a
replica loads it. Work that is runnable elsewhere spends one dispatch retry,
so a unit that keeps killing the servers that take it runs out of them.

Every lease age is compared on the database clock: claims and refreshes stamp
`NOW()`, and the scans compare against `NOW()`.

A server refreshes the leases of the units it still works on
(`judging::LiveDispatches`): a unit is live from the moment its claim takes
it, before its dispatch waits for a dispatcher permit or prepares its input,
until the last clone of its `Dispatch` is dropped. A unit the server owns but
no longer works on (its task was lost) keeps its old heartbeat, so its lease
lapses and a peer steals it.

A live unit that makes no progress for `dlq.max_idle_secs` (default 1 hour)
loses its lease as well, so a wedged dispatch is recovered while its server
lives. Progress is an operation that starts or finishes. A unit waiting for a
dispatcher permit, for room to publish its operations or for a worker to take
them is not idle, and how long ago it was claimed never counts: a server claims
far more than its workers run at once, so under a backlog work is often old and
healthy. Each server keeps this in memory (`judging::Progress`), so progress
writes nothing to the database.

## Claiming

A claim fiber on each server claims work when it is told there is some. A
trigger on `submission_judgement` and `code_run` sends a Postgres
notification on the `broccoli_claim` channel from the transaction that
changes the row, so the submit path pays no extra statement and no path that
queues work can forget it:

- `queued` when a unit becomes `Queued`: a new submission or code run, a
  rejudge, a requeue, a system-error retry or a DLQ retry. Postgres folds
  identical notifications of one transaction into one.
- `freed:<server id>` when a unit owned by that server leaves flight. Only a
  fiber whose last pass was held back by its in-flight cap or by dispatcher
  admission acts on it.

A woken fiber claims a batch, and repeats while each pass fills its batch and
room is left. A pass is one statement per kind of unit, judgements first: it
counts what the server has in flight against its in-flight cap, takes the
`Queued` rows that fit, marks them `Pending` and returns each with everything
its dispatch and the claim's metrics read (the submission's fixed columns, the
problem type, the time it waited). The dispatch starts right after the
statement, with nothing fallible in between, so a claimed unit never waits in
flight without a dispatch; a claim whose rows cannot be read is handed back to
`Queued` spending nothing (`release_claimed`). Wakes that arrive during a pass fold into one more pass, at
least 10 ms after the last one, so a burst is claimed in batches. Every
replica wakes on the same notification; `SKIP LOCKED` in the claim splits the
work. A one-second fallback tick covers notifications lost while the
listening connection was down; every reconnect also wakes the
fiber.

A replica claims only work it can run here. A unit needs exactly the
plugins it uses (`providers::Needs`, built by `PluginLifecycle::needs`):
its contest type's plugin, its problem type's evaluator, its language's
resolver, and its problem's checker format's checker only when the
evaluator declared at registration that it uses a checker (`uses_checker`,
recorded as the plugin's `unchecked_problem_types` in `plugin.governs`). A
problem whose evaluator checks no output (communication) is therefore not
parked by a disabled checker plugin, and work in a language whose plugin is
disabled is parked instead of failing. The evaluator also declares how its
problems' samples are checked (`SampleCheck`): `stdio_diff` when one run's
stdout compared with the sample's output decides, `server_only` otherwise. The
samples endpoint answers it as `sample_check`, read from the registration here
of the type's fleet-wide evaluator (`plugin_lifecycle::sample_check`), and a
type that evaluator has not registered here answers `server_only`, so a client
checks samples itself (`broccoli test --local`) only where that diff is the
evaluator's own. Every key resolves
by one rule, on every replica alike: to its fleet-wide provider, the plugin
with the first id among the enabled ones that provide it
(`PluginLifecycle::provider`, `providers::provider` in SQL, both over
`plugin.is_enabled` and `plugin.governs`). The dispatch runs each key on
that plugin only (`providers::resolve`), never on another provider that
happens to be loaded here, so one contest is never judged by two plugins
under two configs. The provider is the first enabled one, not the first
one some replica happens to have loaded: a transient load failure must not
move a contest to another plugin and its config. While a key's provider is
enabled but loaded on no live replica (its first load failed everywhere, the
fleet is reloading it, the replica that enabled it restarted), work that
needs it is parked, exactly as when every provider is disabled: it stays
`Queued` with `parked_by` naming the plugin (`reason: not_loaded`), a submit
path refuses new work retryably (`503 PLUGIN_NOT_LOADED` with `Retry-After`,
where a disabled provider answers `PLUGIN_DISABLED`; both name the plugin in
`details.plugin_id`), and it runs once a
replica that loads the provider is live (`providers::runnable`,
`PluginLifecycle::closed_by`, which reads the live replicas' loads as of the
last reconcile). An administrator who wants the next provider to take the
key disables the first. The claim and the system-error retry count this
replica's own loads as live whatever its heartbeat row says
(`providers::runnable_here`), so a server whose heartbeat waited on a
saturated pool never parks the work it runs. They take a unit
only when this replica has every key's
fleet-wide provider loaded (`Loaded::here`, read from its registries, so the
check costs no round trip; `providers::runs_here`). Only a key no enabled
plugin provides at all is taken by a replica without it, to fail visibly
instead of waiting unseen: no replica will ever run it, so its system error
stands on the first attempt, never retried, as `NO_PROVIDER`, with a message
naming the role and the key (`judging::fault::missing_plugin`). Each replica
publishes what it has loaded, each key with the plugins that registered it
there, in its `plugin_replica.provides` row. A plugin the unit needs that is
not loaded here at dispatch, while an enabled plugin provides the key (a
reload, an unload, a claim that raced a load), is this replica's fault,
`PLUGIN_NOT_LOADED_HERE`: the attempt is handed back without spending any
budget (`Dispatch::missing_plugin`).

## Judging sessions end in a verdict

A contest plugin judges a submission in a detached session: the host runs its
test cases and calls the plugin back with each result (see
`services/windowed_session.rs`). The plugin records the verdict from a
callback. The session loop returns how it ended, a `SessionEnd`, on every
exit, and the evaluate driver acts on it once:

- `Decided`: the plugin ended the session (finish, cancel, or its answer to
  the last result). A judgement it left open is finalized as `SystemError`
  with `PLUGIN_NO_VERDICT`.
- `Aborted`: a callback failed, or the plugin is gone (disabled, unloaded).
  The judgement is finalized as `SystemError` with `PLUGIN_SESSION_ABORTED`.
- `Lost`: the platform lost the attempt (see [Retry budgets](#retry-budgets)).
  The session ends before the next event reaches the plugin, so the plugin
  never judges from the lost operations, and the judgement goes back to
  `Queued`.
- `Interrupted`: this server is shutting down. Nothing is recorded; the
  shutdown releases the judgement and a peer judges it again.

Every end goes through `fail_dispatch`, fenced on the judgement's epoch and on
it being open, so a verdict the plugin already wrote stands. The after-judging
hooks fire after it, for a judgement it left terminal. While the plugin providing a contest
type is disabled, a submission to its contests is refused with
`503 CONTEST_TYPE_DISABLED`, with a `Retry-After` of 30 seconds (the work
is parked and serves once an administrator enables the plugin); `CONTEST_TYPE_UNAVAILABLE`
(with `Retry-After`) means only that the serving replica has not loaded the
plugin yet.

## A disabled plugin parks the work that needs it

A unit of work needs exactly the plugins it uses (`providers::Needs`, built by
`PluginLifecycle::needs`): the one that provides its contest type, the
evaluator of its problem's type, the resolver of its language, and the checker
of its problem's checker format only when the evaluator registered with
`uses_checker` (an evaluator that does not is recorded in
`unchecked_problem_types`), and, when that checker compiles the problem's
checker source, the language the source is in: derived wherever it is
needed, never stored, by one SQL expression (`providers::checker_language_sql`)
from the stored source and the extensions the checker format's fleet-wide
provider declares in `checker_languages` for a format its `checker_source`
namespace lists in `compiles`, pinned to the Rust rule the checker compiles by
(`broccoli_types::manifest::checker_language`). A
plugin the dispatch reaches for outside those needs stands at once
(`NO_PROVIDER`) instead of being handed back, since no parking waits for it.
It is parked while every plugin that recorded one
of those keys (`plugin.governs`: `contest_types`, `problem_types`,
`checker_formats`, `languages`) is disabled fleet-wide; `providers::runnable` states that in SQL
(`judging::Unit::runnable` over a unit's scan) and
`PluginLifecycle::closed_by` in Rust. Parked work waits `Queued` and resumes
once a provider is enabled again. A new submission or code run that would be
parked is refused: `503 CONTEST_TYPE_DISABLED` for its contest type,
`503 PLUGIN_DISABLED` naming the evaluator, language or checker plugin, both with a
`Retry-After` of 30 seconds. A system error a plugin writes without a code is recorded as
`PLUGIN_ERROR`, so none is shown without one:

- The claim statement takes no judgement or code run of a parked type, so
  nothing is dispatched to a plugin that is not there.
- Unloading a plugin for good cuts every judging session it runs on that
  replica at once (`JudgingSessions::cut`), so each ends `Aborted` now rather
  than when its next result arrives. The replica that made the disable and
  every replica that applies it through its reconcile unload through the same
  `deactivate`.
- A judgement or code run whose dispatch fails while its type is parked (its
  session aborted when the plugin went away, or nothing was registered to
  dispatch it to) goes straight back to `Queued` under a fresh epoch,
  whatever the failure said (`judging::fail_dispatch`): it is never finalized
  as a `SystemError`, spends no budget, and the submission follows it in the
  same statement. The decision reads the fleet-wide `plugin` table, so the
  replica that made the disable and a replica that applied it through its
  reconcile hand the work back the same way.
- The reaper retries no system error of a parked type and confirms none:
  one still awaiting its decision goes back to `Queued` spending nothing, so
  the budget is not spent on attempts nothing can judge. One pick decides
  every awaiting error, so a batch never retries one of a parked type that a
  smaller batch would have handed back. The stuck-job detector hands back
  lapsed work of a parked type without spending a dispatch retry.
- A system error that stands (see [Retry budgets](#retry-budgets)) is a
  decision, not an attempt: it stays what the submission shows while its type
  is parked, whether the dispatch, the plugin or the reaper's confirmation
  made it stand.

A viewer whose submission the plugin governs sees its outcome withheld under
the contest's `plugin_outage`; staff see it `Queued`. Once the plugin is
enabled, the next claim pass (at most the claim fiber's 1 s fallback tick
later) takes the parked work.

## A rejudge replaces a result once it is final

A rejudge applied immediately (`apply_immediately`, the default) of a
submission that shows a result (its current judgement is final and the
submission shows it at a terminal status) does not touch that result. The new
judgement runs beside it, not current, marked `apply_when_final`, so every
board and plugin keeps reading the result it replaces: the submission row
stays terminal, and the current judgement, which plugins join their own
results on, stays the old one. Once the new judgement is final, one
transaction makes it current and projects it (`apply_when_final`, through
`apply_judgement`), and its after-judging hooks fire as for an applied
judgement. A system error the system-error retry may still take back is not
final: the retry decides a replacement as it decides a current judgement.

The dispatch that finishes the judgement applies it at once. A dispatcher
fiber applies every other final replacement within one scan (5 s), whatever
path finalized it: the reaper's exhaustion, a confirmed system error, or a
replica that stopped before applying it. Every replica's fiber and the
dispatch may try one replacement at once: each locks the submission first, in
a statement of its own, then claims the replacement with a write that reads
it as it is under the lock, so one applies it and any other finds nothing.
`apply_judgement` refuses a judgement that is current already, so a result is
never applied, nor its hooks fired, twice.

A later rejudge supersedes a replacement still waiting, and so does an
admin's apply of another judgement; a replacement an admin applies no longer
waits. A replacement judged on inputs the problem has changed since is queued
again at a fresh epoch, to be judged on the current inputs, and still replaces
the result once it is final. A system error is no verdict: a replacement whose
system error stands (once the system-error retry has spent its budget, or at
once for an error that always stands) is withdrawn instead of applied. The
result it would have replaced stays current, the replacement stays in the
version history, and it is dead-lettered as `REJUDGE_FAILED` under its
judgement, so an admin sees that the rejudge failed for the submission.
Retrying that letter opens a new rejudge and resolves the letter, and any later
judgement whose verdict stands resolves it once it is the submission's result.
Applying a replacement resolves its own dead letter, filed if it spent its
retries before it was judged. A rejudge of a
submission still being judged has no result to keep: it becomes current at
once and supersedes the attempt in flight.

The claim takes a replacement in arrival order beside live submissions,
before deferred rejudges (`idx_submission_judgement_claim` is on
`(is_current OR apply_when_final) DESC, created_at`), so a rejudge during a
busy contest is judged as soon as a new submission would be.

While a replacement waits, the result it replaces may still change: the
server SDK's `contest::results_may_change_in` holds for it, so a board after
the contest keeps reporting itself live until the replacement applies. It finds
the waiting replacements through the partial index on `apply_when_final`, so
it reads only those, not every submission of the contest.

A deferred rejudge (`apply_immediately: false`) runs beside the current
judgement in the same way until an admin applies it.

## The submission row is a cache

`submission.status`, `judge_epoch`, `target_worker_id` and the judged output
columns are a projection of the current judgement. Each transition of a
current judgement rewrites them in the same statement or transaction. A
plugin's result write is one statement that writes the judgement and the
submission together.

One projection waits: a current judgement that finalized as a system error
that does not stand yet (`error_stands` is false), which the system-error
retry may still re-judge. A system error its submission already shows as its
final result (a terminal status at the judgement's epoch) is decided, stands
or not, and no retry reopens it (`awaits_retry_decision`).
The submission keeps showing the attempt in flight until the reaper decides
it within one scan (5 s): it requeues the judgement while the submission has
retries left, so the submission goes on to `Queued` and the next attempt; or
it confirms the error once the budget is spent, which marks it standing,
projects it and fires the after-judging hooks. Judging work runs those
hooks as part of itself (a contest plugin's submission call, a detached
session); the reaper and an applied judgement start them in a task of their
own that counts as judging work until they have run
(`spawn_after_judging_hooks`), so neither waits for a hook. A hook event
is delivered at least once to each hook plugin it is for, and once while
every write lands. The replica that dispatches it first records it in
`hook_event` (its id, topic, payload and enablements) with a lease and a
claim token, before its hooks run, so a duplicate dispatch on any replica, or
after a restart, is skipped. Each hook plugin the event is owed to runs on
its own, in plugin id order: a background event's rejections and stops
change nothing, so one plugin's failure (an error, a trap, no answer) never
holds back another's delivery in that attempt. Each plugin whose hooks
answered is recorded delivered in `hook_event_delivery`, and a later attempt
calls only the plugins not delivered; a plugin whose hooks failed keeps its
last error there and stays owed. The event is complete once every hook plugin enabled
fleet-wide that it is for has it, loaded on this replica or not: each
plugin's recorded `governs` lists the hooks its manifest declares, so a
replica that does not load one delivers what it loads and leaves the rest to
a replica that does. Every write of a dispatch is fenced on its claim token,
so a dispatch whose lease lapsed and passed to another records nothing. An
attempt that leaves the event unfinished (a busy plugin, a database outage, a
plugin not loaded here) gives the lease back and sets `next_attempt_at` 10 s
later, doubling with each attempt up to an hour; after 12 attempts the event
is dead-lettered: `dead_at` is set and a `hook_event` message, which
administrators see in the dead letter queue, is filed in the same
transaction, with each attempt and why it failed as its retry history and
each still-owed plugin's last error in its payload. Retrying that message
gives the event a fresh run for the plugins still owed it, and the event
completing resolves the message. A dispatch that is dropped gives its lease back at once, without
waiting on the database, so shutdown is never held up. Every replica
re-scans the table every 10 s: it takes the events whose next attempt is due
and whose lease is free or has lapsed (10 min, so the event of a replica that
died runs again), earliest due first, so events that keep failing never hold
back newer ones; it records and runs the events it could not record itself,
and it deletes completed and dead events after 7 days. Plugins
take a hook event as idempotent. A client therefore never sees a terminal status
that a retry takes back: within an attempt the statuses only move forward,
and a terminal status is final.

## Judge epochs

A judge epoch is the fencing token of one dispatch of one unit, and the
identity of the attempt its results belong to. Plugin writes, dispatch
failures, result rows and the `after_judging:{id}:{epoch}` hook dedupe key
are keyed on it.

- Two judgements of one submission never share an epoch, and a judgement's
  epoch never moves backwards. The submission shows its current judgement's
  epoch, so applying an earlier judgement shows that judgement's epoch again.
- `submission.max_judge_epoch` is the allocator. Every judgement epoch is
  allocated by bumping it inside an UPDATE of the submission row, so the row
  lock serializes concurrent allocators. A code run has one row per run and
  bumps its own `judge_epoch`. Never compute an epoch in Rust.
- A requeue always takes a new epoch, so a write still arriving from the
  dispatch it replaced is rejected.
- A judgement's `test_case_result` rows carry the judgement's own epoch.
  Plugins join results to their judgement on it (IOI's
  `sj.judge_epoch = tcr.judge_epoch`), and a plugin keys the rows it stores
  for a judgement by (judgement, epoch) the same way. `apply_judgement` keeps
  the applied judgement's epoch, so every result row, the host's and every
  plugin's, stays attached without being re-keyed. The apply still allocates
  from `max_judge_epoch`, which locks the submission and names the apply's
  after-judging event (`after_judging:{id}:applied:{n}`), so re-applying a
  judgement fires its hooks again.
- Everything judging reads of a problem is versioned as one:
  `problem.inputs_version` counts every change to its test cases, its time
  and memory limits, its type, its checker format, its additional files
  (graders), its default contest type, which contests it is in and each
  one's type, and the stored configs of every namespace a plugin declares a
  judging input (`judging_input`, its checker source among them) at the
  problem's, a contest problem's and a contest's scope (every problem of the
  contest). A plugin-scope config of a judging input moves that plugin's own
  `inputs_epoch` instead, and a judgement records the epoch of each plugin it
  is judged by (`plugin_epochs`, the fleet-wide providers of its needs), so
  such a change reaches exactly the work that plugin judges and locks no
  problem row. A config of any other namespace counts nothing. Database
  triggers count them (`judging::inputs`), reading which namespaces are
  judging inputs from each plugin's recorded `governs`, which a replica
  records from the manifest as it registers the plugin and again whenever a
  change is published, so a plugin no replica loads still declares its
  inputs; every write path counts a change without knowing to. The dispatch reads the
  problem and its test cases in one snapshot and stamps the judgement with
  that snapshot's version (`judging::stamp_inputs_version`). A plugin reads
  its configs later, while it judges, so a change between the stamp and that
  read counts after the stamp: the judgement shows as judged on earlier
  inputs even if it read the new config, which only over-labels. Applying a
  judgement judged against other inputs than the problem has now is refused
  with `409 JUDGED_ON_OTHER_INPUTS` unless the request says `force=true`,
  since its verdicts would show beside inputs they were not judged with; a
  forced apply marks the judgement `judged_on_earlier_inputs`, which staff see
  in its Versions card.
- A judgement that stops being current while still in flight is finalized as
  `Superseded`, a status of its own: it never got a verdict, so it is
  history, not a system error. No retry takes it, and applying it is refused
  (`400 VALIDATION_ERROR`); the version history shows it as superseded,
  without an apply action.
- A plugin writes only the unit its own call was dispatched with. The
  dispatch (`judging::Dispatch`: the plugin it went to, the judgement or code
  run at its epoch, and its faults) rides in the call locals of the dispatch
  call, the calls nested in it and the detached callbacks it starts; every
  `host.submission.*` and `host.code_run.*` write, and a detached session
  that names a judgement to finish, is refused unless the caller owns that
  dispatch and names its unit. A write from a route, a timer, a checker or an
  evaluator of the same call tree is refused before it reaches the database.
- The database fence (`write_fence`) then admits the write only while that
  judgement is not finalized at the dispatched epoch.

## Retry budgets

`RetryBudget` is the one rule: another retry is allowed while fewer than
`max` were spent.

- `submission_judgement.dispatch_retries` and `code_run.dispatch_retries`
  count requeues after an abandoned dispatch, against
  `server.max_dispatch_retries`. The lease steal and the stuck-job detector
  share this budget.
- `submission.system_error_retries` counts system-error retries since the
  last rejudge, against `server.max_system_error_retries`. Each such retry
  starts the judgement with a fresh dispatch budget. A rejudge resets it.

Only a failure of judging the submission spends the system-error budget.
Everything that works for one dispatch (its plugin calls, their operations,
evaluate batches and detached sessions) shares the `DispatchFaults` of its
`Dispatch`, and
whatever meets a platform fault records it there: a publish the queue
refused (`QUEUE_UNREACHABLE`), an operation the queue lost
(`OPERATION_LOST`), a worker without a platform tool
(`PLATFORM_TOOL_MISSING`), a fleet with no live worker that takes work
(`NO_CAPABLE_WORKER`), a plugin the unit needs that stopped being loaded on
the replica that claimed it (`PLUGIN_NOT_LOADED_HERE`), a statement the
dispatch or its plugins ran that the database could not serve
(`DATABASE_UNAVAILABLE`): the database lost. A plugin's connection that is
lost is checked with one probe on the host's own pool. If the host database
is gone too, it is an outage, handed back however often it happens. If the
host database answers, only the plugin's connection was lost (a fast restart,
a failover or a connection reaper ended its backend): the platform's too, so
it is handed back (`DispatchFault::ConnectionLost`), but only
`LOSS_HANDBACKS` (5) times per unit, counted on the unit's row
(`lost_handbacks`), and after that it is a failure judging the submission,
within its retry budget, recorded as `PLUGIN_SQL_CONNECTION_LOST` (and
contention past its cap as `PLUGIN_SQL_CONTENDED`), never as a host database
outage the host database did not have. The cap bounds the one route a plugin has to end its
own backend: the plugin SQL guard refuses the statements that would
(`pg_terminate_backend`, `pg_cancel_backend`, `pg_signal_backend`), but
dynamic SQL escapes a text guard. One rule records it,
`host_funcs::host_db`: plugin SQL where every unavailable statement ends
(`host_funcs::sql::unavailable`, through `host_db::fail_under`), the host's
own SQL in a host function through `host_db::failed`, and the dispatch's own
statements (reading the inputs, stamping their version) through
`host_db::dispatch_failed`, as `common::db::outage` decides it. Each of these
faults is a hand-back
(`SystemErrorClass::HandBack`): the platform lost the attempt, and it never
becomes a verdict. A hand-back for a database outage is queued
`OUTAGE_HANDBACK_DELAY` (2 s) ahead, so an outage that persists never hands
one unit back and forth in a loop. Plugin SQL that found no connection or permit free in
time, for a call that held none, is contention with the work running beside
it (`DATABASE_BUSY`, `DispatchFault::SqlContended`): it hands back the same
way, but only `CONTENTION_HANDBACKS` (5) times per unit, counted on the
unit's row (`contended_handbacks`) so the cap holds across replicas, and is a
failure judging the submission after that, within its retry budget. A plugin
that waits for a connection while its own call already holds one (an open
transaction) is failing on its own: the call answers it an error, and the
attempt spends the submission's budget as any plugin error does. The judging session ends as `Lost` before another result
reaches the plugin, a plugin write that would finalize the judgement is fenced
out like a stale dispatch's, and the dispatch ends through `fail_dispatch`,
which sends the judgement back to `Queued` under a fresh epoch spending
nothing. The submission follows in the same transaction, so no client and no
after-judging hook sees a `SystemError` that is then taken back.

A failure every attempt repeats stands at once (`SystemErrorClass::Stands`): a
contest plugin's refusal (`PLUGIN_REFUSED`), a problem its contest plugin says
cannot be judged (a `SystemError` written with `SubmissionUpdate::stands`,
for example IOI's and ICPC's `NO_TEST_CASES`), the problem's checker
failing (`CHECKER_FAILED`), or another program the problem supplies failing
(`PROBLEM_FAILED`). The judgement records it in `error_stands`, which
the reaper reads; the submission shows it at once. A checker plugin reports
the checker failing on its verdict
(`CheckerVerdict::checker_failure`, set by the standard testlib checker when
the checker does not compile, was killed by a signal, failed to start,
declared its own failure with testlib's `_fail` (exit code 3), or exited with a
code testlib gives no meaning or with a partial score that is not a finite
number); the host records it as the dispatch's fault, so the
system error carries the code and how the checker failed (staff only, like
every system-error diagnostic). An evaluator plugin reports a program of the
problem failing (a manager whose source the compiler rejects, or that
exits non-zero, dies of a signal of its own or prints no valid score while no
contestant failed on its own, however early the contestants exited, since
contestants normally exit before the manager scores; a contestant's own
failure stands over the manager's, a manager killed by SIGPIPE wrote to
contestants that had left, which is theirs, a wrong answer, and a manager that
judges a short interaction says so with its score) on the case's verdict (`TestCaseVerdict::problem_failure`, set by the
communication evaluator); the host records it the same way, as
`PROBLEM_FAILED`, where it receives the evaluator's verdict
(`evaluate_batch::dispatch`), so the system error the contest plugin ends the
submission with stands without the contest plugin knowing why. A code run
records the same fault as `CUSTOM_INPUT_REJECTED`
(`judging::plugin_writes`): its input is the contestant's own and nothing
validates it before the problem's program reads it, so the input is the
likely cause and the contestant is told to check its format. Any other
system error is retried within the budget.

A system error's class is decided where the failure is observed and recorded
with it (`DispatchFailure` for a dispatch, `judging::as_recorded` for a
plugin's write), never read back from its error code, so no code a plugin
writes, whatever its text, can pass for a host class. Every write a plugin
makes to a judgement or a code run goes through `as_recorded`: the plugin's own
error code is recorded as `<plugin_id>.<CODE>`, its word that a system error
stands counts only on the write that ends the unit in one, and a fault the
dispatch met decides the code of a system error, recorded bare, and whether it
stands. A plugin's system error is a terminal write with a `SystemError`
verdict, whichever terminal status it carries; the judging scans read a
finished row by the same rule. The UI translates a plugin's code from that
plugin's pack only.

How a dispatch's plugin call ended is one rule for both dispatchers
(`judging::CallEnd::of`): a call the host could not serve (its deadline,
admission, the plugin between loads, an instance it could not build) ends as
`PLUGIN_UNAVAILABLE`, any other call error as `PLUGIN_EXECUTION_ERROR`, a
refusal as `PLUGIN_REFUSED`, output the host cannot read as
`PLUGIN_INVALID_OUTPUT`. A host function that calls into another plugin
(a checker or language resolver) passes on the callee's unavailability: the
caller's call fails as unavailable too (`PluginInvoker::call_raw`). A call
that runs out of time is a judging failure, not a hand-back, so a unit that
always outlasts its deadline still ends.

A code run follows the judgement's rules: its plugin call carries the
dispatch's faults, a write that would finalize an attempt the platform lost is
fenced out, and `fail_dispatch` hands a lost or parked run back. A code run is
never retried as a system error, so every other failure stands.

A missing platform tool is the worker's fault, never the submission's. A worker
that lacks one reads no task at all: it stays live, and its heartbeat lists the
missing tools, so the Operations page shows it as not taking work and does not
count it among the workers taking work; while no live worker takes work, the
page says so, and its queued count shows the backlog waiting for one. A task reaches
it only if a tool goes missing while the worker holds it; the attempt is handed
back for a worker that has the tool. A pin never holds work for such a worker:
an admin cannot name it as a rejudge target, a task pinned to it goes to the
shared stream, and pinned tasks waiting for it when it stops taking work move
there within a reclaim tick (see [Message queue](./message-queue.md)). The
claim fiber claims only while some live worker takes work
(`WorkerSlots::takes_work`): with no live worker at all, or only workers that
take none, it claims nothing, so submissions wait `Queued` instead of reading
as being judged while nothing runs them. Work already dispatched when every
live worker stops taking work is handed back the same way: every operation the server waits for fails as
`NO_CAPABLE_WORKER` and gets its cancel key, and an operation started
meanwhile is refused when it publishes
(`consumers::operation_result::hand_back_while_none_accepting`). Workers
announce each change of whether they take work, so the claim fiber sees it at
once.

## Dead letters

A unit that spends its dispatch retries is dead-lettered under its subject:
its submission for a current judgement, otherwise the judgement or code run
itself (`DlqSubject`). A subject has at most one `dead_letter_message` row.
Dead-lettering it again reopens the row and appends the occurrence to its
retry history.

A submission's row resolves itself: when its current judgement finishes with a
verdict that stands (anything terminal but a system error), the same statement
resolves the row and leaves `resolved_by` NULL. A DLQ retry rejudges a
submission whose verdict is a `SystemError` and records the retry in the
history, leaving the row open until the rejudge recovers. A DLQ retry of a
failed rejudge (`REJUDGE_FAILED`) opens a new rejudge and resolves the
submission's rows with that code, since the new one reports its own failure.
Nothing re-judges any other stuck deferred judgement or code run, so an operator
resolves those; discarding the judgement resolves its row. An operator resolution names the operator.

An operation task that a worker dead-letters (its execution retries or its
deliveries ran out) carries the judgement it ran for, so its row is filed
under that submission (`submission_id`, with the judgement id in the
payload). The statement that gives the submission a verdict that stands
resolves these rows with the submission's own, and a row that reaches the
database after that verdict (dead letters travel through the queue) is
resolved as it is filed. An operation row with no submission ran for no
judgement.

## Locks

Rows are locked in one order: a submission, then its judgements, then dead
letters. A statement that touches many rows (a scan, the lease refresh) takes
them in id order with `SKIP LOCKED`, so it never waits on a busy row and never
deadlocks with a rejudge or a plugin write.

A contest's rows come before its participants' rows. Changing contestants'
own time (`services::participant_time`) or removing a participant locks the
contest row `FOR UPDATE`, then the participants' rows in user id order. A contestant's submission or code run locks the contest
row `FOR KEY SHARE`, then reads the participant's row `FOR SHARE` to check
their window again before it writes (`lock_participant_window`). The write's
foreign key would take the contest row anyway, so taking it first keeps the
two in one order and they never deadlock.

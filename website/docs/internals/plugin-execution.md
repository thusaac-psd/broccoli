---
title: Plugin execution
sidebar_label: Plugin execution
sidebar_position: 5
---

# Plugin execution

Every call into a plugin guest goes through one path, `PluginInvoker::call_raw`
in `packages/plugin-core/src/traits.rs`, and one model in
`packages/plugin-core/src/executor.rs`. A call is admitted, runs on a guest
thread with a deadline, and gives its CPU back whenever it waits.

## Why the model looks like this

An Extism call runs on the thread that makes it until the guest returns, and
host functions bridge back into the async runtime with `block_on`. So a call in
progress always owns an OS thread, and dropping the future that awaits it stops
nothing. Two consequences shape everything below:

- Anything that queues must queue before the thread is taken. A call that waits
  for capacity while holding a blocking thread exhausts tokio's blocking pool
  under a slow plugin, and with it everything else on that pool.
- Holding capacity across a host wait deadlocks judging. The contest
  `on_submission` call (`services/submission_dispatch.rs`) sits in
  `get_next_evaluate_result` and `get_next_operation_result`
  (`host_funcs/evaluate.rs`, `host_funcs/dispatch.rs`) for the whole judgement,
  while its evaluator calls are separate calls that need capacity to run.

## Admission

`packages/plugin-core/src/admission.rs` holds `C` CPU tokens per server,
`TOKENS_PER_CORE` (2) per available core unless `plugin.max_concurrent_calls`
says otherwise; a setting below `MIN_TOKENS` (2, one per class) is raised to it
with a warning. A token means "running guest code", not "call in progress".

| Class         | Calls                                                             | Share        |
| ------------- | ----------------------------------------------------------------- | ------------ |
| `Interactive` | visibility queries, request hooks, plugin HTTP routes             | `ceil(C/2)`  |
| `Background`  | judging, operations, detached callbacks, timers, background hooks | `floor(C/2)` |

- A class may borrow the other's idle tokens. A token freed while both classes
  wait goes to the class below its share, and within that class to a resuming
  call first, so neither class starves the other under a flood.
- A queued waiter is an async future holding no thread. Dropping it, as a client
  that went away does, leaves the queue.

Request path calls (`Write`, `Request` and `Route`, the interactive kinds) are
admitted per plugin function and kind, its lane: the calls of one function cost alike, while two
functions of one plugin can cost a thousand times apart. A slow route therefore
never decides what happens to a cheap visibility query.

- One lane holds at most `Capacity::lane_cap` tokens, `max(1, C/2)`. However
  many calls a slow function gets, the other half of the tokens stays free for
  every other function, including other routes of the same plugin. A call
  parked in a host function (waiting on the database) holds no token, so it
  leaves its lane's room to the next call: a cheap route that mostly waits,
  such as a participant's own scoreboard row, runs as many calls at once as
  its kind's cap allows, while calls running guest code still stop at half the
  tokens. A parked call resumes ahead of queued calls whatever its lane holds.
  A lane also admits at most `Capacity::lane_admitted_cap` calls, half its
  kind's cap (at least `lane_cap`), parked or running, so one function whose
  calls all wait on a slow database leaves the other half of its kind's cap
  to every other function.
- One plugin's route calls together, reads (`Route`) and writes (`Write`
  for a route), over all its routes, hold at most
  `Capacity::plugin_cap` tokens, `max(1, C - 2)`. With three or more
  tokens a plugin with many slow routes always leaves one token for the host's
  `Request` calls and one for another plugin's routes, however many of its
  route calls are writes. The host's own calls of a write request (a
  submission's hooks and visibility queries) are not the plugin's routes and
  are never counted here, so a submission is not held back by the routes
  people poll on its contest's plugin. With two tokens its
  routes hold at most one and the other is shared, host calls first. A
  plugin's `Request` work (its visibility querier, its request hooks) is not
  counted here: the host makes those calls for the core API, and its own lanes
  bound them.
- A request path call queues at most `admission::SHED_WAIT` (2 s), then fails
  with `PluginError::Unavailable`, a 503 `PLUGIN_UNAVAILABLE` with
  `Retry-After`. No call waits out the request's deadline in the queue, even
  when a burst of slow calls arrives after only cheap ones.
- A call whose lane is full is refused at once when the lane's own queue is
  expected to take longer than `SHED_WAIT` to drain: the calls queued in the
  lane plus itself, times the running average duration of that lane's finished
  calls, over the lane's admitted calls. A lane with no finished call yet sheds
  nothing at once.
- `Request` calls, the host's own visibility queries and request hooks that the
  core API depends on, take a freed interactive token ahead of `Route` calls
  (plugin HTTP routes).
- Every interactive call made for a request that changes something (any
  method but `GET`, `HEAD` and `OPTIONS`) is a `Write` call, whatever plugin
  or function it reaches: a submission's `before_submission` hooks and
  visibility queries, a plugin route answering a `POST`. The request scope
  decides it (`server::request_call`), so no call site names a plugin. A
  `Write` call queues in lanes of its own, so reads of the same function never
  fill its lane, and takes a freed interactive token ahead of every `Request`
  and `Route` call while writes hold fewer than
  `Capacity::write_priority_cap` tokens (half the interactive share); past it
  writes queue behind reads, so a flood of writes (a script pressing Print)
  always leaves reads their share. A write whose lane is full is refused at
  once only when the lane's queue is expected to take longer than
  `admission::write_wait_budget`, half the time left to its deadline, to
  drain; otherwise it waits, however many are queued. A person's action runs
  as soon as a guest frees, and a burst of submissions at the contest's last
  second is not refused while the server can serve it in time.
- Background calls are never shed and queue until their deadline.

Every admitted call holds one guest thread until it returns, parked or not, so
each `CallKind` has its own cap on admitted calls:

| Kind        | Calls                                  | Cap                                |
| ----------- | -------------------------------------- | ---------------------------------- |
| `Request`   | visibility queries, request hooks      | `REQUESTS_PER_TOKEN` (4) per token |
| `Route`     | plugin HTTP routes                     | `REQUESTS_PER_TOKEN` (4) per token |
| `Judging`   | `on_submission`, `on_code_run`         | this server's in-flight cap        |
| `Work`      | evaluators, detached callbacks, timers | this server's fan-out bound + `C`  |
| `Hook`      | background hooks                       | `C`                                |
| `Lifecycle` | `init`, no token                       | `LIFECYCLE_CAP` (4)                |

The kinds are separate so one at its cap never holds back another: contest calls
parked for their verdicts fill the judging cap and leave the work cap, where the
evaluator calls that produce those verdicts run, untouched. The server keeps the
judging and work caps at its current shares
(`dispatcher::fanout::spawn_admission_sizing`).

The kind is a required argument. `CallOptions` has no default and the trait has
no convenience `call`; every site picks `interactive`, `route`, `judging`,
`background`, `background_hook`, `lifecycle` or `nested`. Hooks take theirs from
the dispatch site (`hooks::dispatch_hooks`), because one `PluginHook` serves
both the `before_submission` request path and background notifications.

The pool lookup happens after admission, so a call queued across a reload runs
on the new version. A reload builds the new entry in full before it replaces the
old one, so a call never finds the plugin between versions, and a reload that
fails leaves the old version serving.

## Guest threads

Guests never run on tokio's blocking pool. They run on
`plugin_core::threads::GuestThreads`, which hands a job to an idle thread or
starts one and never queues. It does not need to: the threads in use are at most
one per admitted call and nesting level (`Caps::threads`, `MAX_DEPTH` times the
sum of the caps), so a call never holds a token while it waits for a thread, and
the thread count is a sum of explicit caps. Idle threads leave after 30 s.

## Parking

Every host function declares whether it waits on something outside the guest
(`host_funcs::Waits`) where it is built (`host_funcs::host_function`). One that
`Blocks` (SQL, storage, timers, submissions, config, result waits, batch starts,
cancels that reach Redis, nested calls) runs its whole body inside
`plugin_core::executor::parked`: the call's token goes back, and on return it
takes one back ahead of its class's queued calls (`Admission::resume`). One that
`Returns` at once (`log_info`, the `register_*` registry updates, starting a
detached session, cancelling an operation batch) keeps its token, so a guest
that logs never risks waiting for a token it just held. A burst of contest
submissions therefore all proceed even when there are far more of them than
tokens: each holds a token only while its guest is actually computing.

The thread-local `CallScope` that carries the token, class, deadline and depth
is installed and restored by a guard, so a panicking guest or host function
cannot leave a stale scope behind.

Plugin SQL is parked too, so more calls can wait on the database than there are
tokens. The plugin database pools are sized from the token count and wait for a
connection as long as the call timeout; `PoolSizes` in
`packages/server/src/database.rs` states the rule. Each plugin's SQL runs on a
pool of its own, within that shared budget; see
[Plugin database access](./plugin-database.md).

## Registered keys

Several loaded plugins may register the same key (a contest type, a problem
type, a checker format, a language): every registration is kept
(`registry::Providers`), and the key resolves to the provider whose plugin id
sorts first. The rule depends only on which plugins are loaded, never on load
order, so servers that load the same plugins agree, and unloading the resolved
provider hands the key to the next one instead of dropping it.

## Nested calls

`checker:resolve`, `checker:interpret` and `language:resolve`
(`host_funcs/checker.rs`, `host_funcs/language.rs`) call back into plugins with
`CallOptions::nested()`.

- They run on a guest thread of their own. Running them inline would nest
  `block_on` inside `block_on` and panic.
- They skip admission. The parent is parked in that host function, so the nested
  call takes a token the way a resuming call does, and inherits the parent's
  class and the earlier of the parent's deadline and its own call timeout.
- Depth is capped at `MAX_DEPTH` (3), the deepest chain the host makes: an
  evaluator resolves a checker, and a testlib checker resolves its own source's
  language. The cap cuts every cycle off and bounds the threads an admitted call
  holds, one per level, which the thread budget reserves.
- One instance is never re-entered: each call leases its own instance, so a
  nested call into the same plugin gets a second store.

## Deadlines

Every call has a deadline. Interactive calls use the request's
(`crate::request_deadline`, set per request by a middleware around the request
timeout to `PLUGIN_DEADLINE_MARGIN`, 1 s, before that timeout, so a call that
cannot finish answers 503 before the timeout layer answers 408), hooks the
earlier of that and 30 s, timers their claim lease, judging and operations
`plugin.call_timeout_secs`.

One process-wide thread (`packages/plugin-core/src/deadline.rs`) keeps a heap of
`(Instant, CancelHandle)` for every running call and cancels a guest whose
deadline passes. The guest traps at its next function entry or loop iteration;
one parked in a host function traps once it returns to guest code and reaches
one.

The workspace patches extism (`third_party/extism`) so that a call's cancel and
manifest timeout bound every piece of guest code the call runs. extism arms the
store's epoch deadline and registers the call with its timer thread before it
instantiates the guest, so the guest's start function and `_initialize` run
under the same cancel and timeout as the export; building an instance does not
instantiate the main module; and after an instantiation that failed, a cancelled
one included, the next call starts from a fresh store instead of a
half-initialized instance. The same holds after any call whose guest did not
return normally: a trap (cancel, timeout, out of fuel, a guest panic), a failed
host function or a WASI exit leaves the guest's memory possibly half updated, so
extism rebuilds the store before the instance's next call, and the instance
stays in its pool. An error the guest returns through its output keeps the
store. A cancelled call fails like any other, so the host maps it to
`PluginError::Unavailable`. `packages/plugin-core/tests/extism_cancel.rs` checks
these cases.

A cancel handled before extism registers the call finds no call to stop.
`deadline::watch` runs just before `Plugin::call`, and extism registers the call
once it holds the instance and has replaced a store the previous call left
unusable; no guest code runs in that window. The deadline thread therefore
repeats a call's cancel, doubling the gap from `CANCEL_RETRY` up to
`CANCEL_RETRY_MAX`, until the call returns. The manifest timeout, the call
timeout plus `TIMEOUT_BACKSTOP_MARGIN`, ends a guest the deadline thread never
cancelled.

The host's long waits end at the call's deadline too: `get_next_evaluate_result`
and `get_next_operation_result` cut the wait a guest asks for at
`executor::current_deadline`, and a plugin's SQL waits for a connection permit
no longer and has each statement cut there (see
[Plugin database](plugin-database.md#deadlines)).

A call still queued at its deadline, or cancelled at it, fails with
`PluginError::Unavailable`.

A call that fails as unavailable logs nothing of its own: the caller answers it,
and the host function that marked it logs one line for its cause. Any other
failed call logs one `Plugin call failed` warning with its reason
(`failure_reason`), every cause of its error without the wasm backtrace. extism
logs a failed call only at `debug`.

## Plugin log lines

Every line that carries a plugin's text passes one sink,
`plugin_core::guest_log`: the lines a guest logs through extism's `log_*`
imports (linked into every instance, whatever its permissions) and the `logger`
capability's `log_info`, and every host line about a plugin
(`guest_log::about`): the `Plugin call failed` warning, a route's server-error
body, a hook's failure, a visibility query's failure and a plugin statement's
own error (`host_db::refused`). Each line names the plugin by its Broccoli id
(`plugin_id`, from the call scope, not extism's instance id). The plugin's text
is written as `guest_log::plugin_text` makes it: every character that acts on
how a line shows escaped (a control character such as `\n`, `\r`, `\t` or
`\u{1b}`, a line or paragraph separator such as `\u{2028}`, a format character
such as the bidirectional override `\u{202e}` or a zero-width space), so a
plugin cannot draw a line, a colour, reordered text or a fake host line in the
text and pretty formats, then cut to `MAX_LINE_BYTES` (2 KiB) at a character
boundary, saying how many bytes it left out; a failed call's reason, which every
answer and log line about the failure carries, is made the same way. Each plugin
has a budget of `BURST` lines (100), refilled at `PER_SECOND` (20) a second, for
its guest's lines and another for the host's lines about it, so a plugin that
floods its own lines never hides the host's warnings about its failures: a line
over a budget is dropped, the first drop logs one warning that the plugin logs
over its rate, and the next line admitted is preceded by one that says how many
were dropped. Every such line goes to the `plugin` target at most at `WARN`: a
guest's `error` and `warn` are both logged at `WARN` with `guest_level` naming
what it asked for, and a host line about a plugin is a `WARN`, so no plugin
writes a line that reads as the host's own error. A plugin that fails what a
request needed of it answers `AppError::PluginFailed`: the client sees the
host's internal error, and the plugin's text goes only to the host's line about
the plugin (`PluginFailure::new` bounds the text when the error is built, so its
debug print is bounded too), and its response is marked (`error::PluginCaused`),
so the HTTP trace layer, which logs a host failure (`error::is_host_failure`) as
the host's `ERROR`, does not log it again: a contestant calling a failing plugin
route at will writes only lines under that plugin's budget. A designed state is
not a failure either: an answer whose code is marked `retryable`
(`HostCode::is_retryable`, every code answered with `Retry-After`: an outage, a
plugin out, a full queue) and a not-ready `/readyz` are marked
`error::DesignedState` and logged at `DEBUG`, so a gateway probing readiness or
a client retrying an outage never fills the log with host errors; an internal
error stays an `ERROR`. A host line about a plugin that carries the host's own
error (a database or queue failure) logs it as `host_error`.
`tests/integration/source_invariants.rs` checks that in the server and the
plugin runtime no log line at any level names a plugin and carries an error's
text other than as `host_error`, and no internal error carries a plugin's
answer.

## Unloaded instances

Each loaded plugin's instance pool carries a `pool::Liveness`, live until the
plugin is unloaded (`unload_plugin` retires it). A reload replaces the pool
without retiring the old one, so a call made across a reload finishes on the
version it started on, and the new version takes the old pools over
(`PluginEntry::succeed`): the unload retires every pool a call of the plugin
still runs on, whichever version it started on. A version takes over only the
replaced pools a call still runs on; a pool whose calls have all ended is
dropped at the next reload. A call holds its pool's liveness from the moment it
looks the pool up under the registry lock, before its guest thread starts, so no
reload can drop a pool a call is about to run on. A reload that does not take
(its load fails, or the fleet refuses it) puts the old version back and retires
the refused version's pool alone (`PluginEntry::discard`). Every unload, a
disable or the fleet forgetting the plugin, goes through
`plugin_lifecycle::deactivate`, which also cuts the plugin's judging sessions
and drops its SQL pool.

A call already running when its plugin is unloaded keeps its instance until its
guest returns, but it can no longer reach the host: the call scope carries the
instance's liveness, and `host_funcs::host_function`, which builds every host
function, refuses each host function of a retired instance
(`executor::instance_retired`) and fails the call as unavailable. A call that
had looked the pool up but not yet leased an instance fails with
`PluginError::NotLoaded`. Its plugin SQL is refused the same way, under the lock
provisioning holds, so a stale call never provisions a role the unload retired.

## Unavailable is never a decision

`PluginError::is_unavailable` is true for an error that says the plugin cannot
answer right now, never anything about the request: `Unavailable` (the
deadline), `ShuttingDown` (the server is draining), `NotLoaded` (the plugin is
not loaded here) and `InstanceBuild` (no instance could be built).

- `visibility::query_plugins` returns a `Result`. An unavailable querier becomes
  `AppError::PluginUnavailable`: `503 PLUGIN_UNAVAILABLE` with `Retry-After: 2`.
  It is never folded into `Deny`, which would turn a list into an empty page, a
  cursor into a 400 and a single read into a 404. A resource governed by a
  visibility plugin that is not loaded is the same 503 (see
  [Visibility](visibility.md)). Every other querier failure is a broken answer
  and still denies the batch.
- A blocking hook that is unavailable is the same 503, not a fail-closed
  rejection; a notify hook that is unavailable is skipped.
- Interactive calls are never retried server side. The web client treats the 503
  as a temporary state (`isTemporaryApiError` in
  `packages/web-sdk/src/api/errors.ts`) and TanStack Query retries it with
  backoff.
- Background callers keep their own semantics: a timer delivery cut at its lease
  is retried after the lease, a judging call that reached its deadline is a
  system error the SystemError reaper rejudges.

## Judging fan-out

The test cases a server has outstanding at workers are bounded by
`dispatcher::fanout::Fanout`: this server's share of
`TEST_CASES_PER_WORKER_SLOT` (3: one running, the worker's read-ahead and one on
its way) per live worker slot across the fleet. `WorkerSlots` is the one record
of live capacity: the sum of `max_concurrency` over the worker heartbeats and
the number of live servers (`common::liveness::live_workers_and_server_count`,
one `SCAN` over both roles and one pipelined read). One task keeps it current:
it reads again whenever a worker announces that it arrived, left, or started or
stopped taking work (`common::liveness::changes_channel`), just after the
soonest a live worker's key can expire, and at least every 15 s. Nothing else
reads liveness for sizing. Every figure derived from it has one owner:

| Figure        | Owner                                        | Value                                                |
| ------------- | -------------------------------------------- | ---------------------------------------------------- |
| Fan-out bound | `dispatcher::fanout::fan_out_limit`          | this server's share of 2 per live slot               |
| In-flight cap | `dispatcher::claim::in_flight_cap`           | this server's share of 8 per live slot, at least 256 |
| Queue cap     | `dispatcher::queue_depth::derived_queue_cap` | 200 per live slot fleet-wide, at least 5000          |

Until any capacity is seen, one slot per local core is assumed for fan-out and
the floors apply. Inside one operation batch, publishes run in a fixed window
of 32.

## Memory

Pools (`packages/plugin-core/src/pool.rs`) build instances on demand and keep
returned ones, most recently used first. Memory is bounded globally by
`MemoryBudget` (`packages/plugin-core/src/memory.rs`):

- The signal is the linear memory of every live instance, summed over every
  pool at most every 50 ms when an instance is returned. An instance's memory is
  what its store's memory limiter has granted, every memory's initial size (the
  extism kernel's included) plus each growth (`Plugin::memory_bytes`, a patch to
  the vendored extism). It is a size, not resident pages: memory a guest grew
  into but never touched counts in full. An idle instance is read at each check;
  a leased one counts what it held when it was leased, since its store is in
  use, and a freshly built one holds only the kernel's memory until its first
  call instantiates the guest.
- The native heap is not counted: dropping an instance cannot shrink it, so a
  process-wide signal would drop and rebuild an instance on nearly every call
  once the native heap alone reached the budget.
- Once the sum is above the budget, idle instances are dropped least recently
  used first across every plugin, keeping `WARM_PER_PLUGIN` per plugin, until it
  is under the low watermark (nine tenths of the budget). The gap keeps a sum
  hovering at the budget from evicting on every return.
- An instance that has moved more than `MemoryBudget::recycle_after` bytes of
  call input and output (a 64th of the budget, 32 MiB to 512 MiB) over at least
  `RECYCLE_MIN_CALLS` calls is dropped when it returns, the warm one included:
  its allocator's high-water mark grows with the data it handled, growth the
  budget sees only once the instance is idle.
- Rebuilding an instance instantiates a cached module. wasmtime keeps compiled
  modules on disk, under `plugin.cache_dir` (`config::compile_cache_config`), so
  a rebuild deserializes in a few milliseconds instead of compiling (about 300
  ms for the ICPC plugin). The instances of a plugin do not share one wasmtime
  `Engine`: a cancel bumps its engine's epoch, which would trap every instance
  on it.
- The budget holds pools by weak reference, so a pool a reload replaced is still
  trimmed until its last lease returns.
- The budget is 1/2 of the memory limit of the process's cgroup (cgroup v2: the
  `0::` path in `/proc/self/cgroup`, then `memory.max` of that cgroup or its
  nearest limited parent; cgroup v1: `hierarchical_memory_limit` in the
  `memory.stat` of the memory cgroup `/proc/self/cgroup` names, or of the
  hierarchy root when the container sees only its own cgroup), leaving the other
  half to the native heap, or 1/8 of `MemTotal` without one, because the
  single-host compose shares the machine. `plugin.memory_budget` overrides it.
- Each instance keeps a runaway cap on its linear memory (`memory_max`), half
  the budget and at most 1.5 GiB.

`broccoli_plugin_instances_live`, `broccoli_plugin_wasm_memory_bytes` (the
budget's signal, split by plugin) and `broccoli_plugin_calls_in_flight` are
per-plugin gauges; `broccoli_plugin_admission_queued_total` and
`broccoli_plugin_admission_wait_duration_seconds` show contention.
`broccoli_server_resident_bytes` is the process's resident set, and
`broccoli_server_jemalloc_bytes{stat}` (`allocated`, `active`, `resident`,
`retained`, read from one snapshot per scrape) are the allocator's own counters
(`memory_metrics.rs`): the resident set minus jemalloc's `resident` is roughly
the instances' linear memory plus compiled code and thread stacks.
`broccoli_plugin_wasm_memory_bytes` is the granted size, so it can read above
that difference. `broccoli_server_cache_bytes{cache}` and
`broccoli_server_cache_entries{cache}` show the bounded caches (`shared_reads`,
`visibility_answers`).

Set `plugin.memory_budget` explicitly. It counts plugin linear memory only, so
set it to what instances should keep at the peak, and give the container the
native heap plus the budget, with headroom. Setting it also moves the recycle
threshold (a 64th of it, 32 MiB to 512 MiB) and the per-instance cap (half of
it, 64 MiB to 1.5 GiB). The automatic budget, half the container limit, moves
them the same way: a 4 GiB container gets a 2 GiB budget, a 32 MiB recycle
threshold and a 1 GiB cap. A budget below what the instances in use hold drops
idle instances on nearly every return and rebuilds them; a steady climb of
`broccoli_plugin_instance_evicted_total` says to raise it. A server needs about
5 GB of native heap plus 50 to 70 MB per live instance, a measured average over
every instance (`broccoli_plugin_instances_live`, summed over plugins). In a
5,000-viewer contest-day load test (12 CPUs, ICPC and IOI contests with their
default private boards), the native heap stayed about 5 GB whether 5,000
live-update streams were open or not (the streams added about 0.3 GB); about 100
instances came to about 10 GB resident, and on a build that answers faster and
runs more board computations at once, about 240 instances (about 200 of them
ICPC and IOI) came to about 20 GB. A private board answers each signed-in
contestant's poll with its own plugin call, so 5,000 contestants polling every
30 seconds make about 170 board calls a second, and the ICPC and IOI pools grow
to the calls in flight at once; a public board costs one computation per board
per `max_age_ms` (2 seconds), shared by every viewer. Estimated from resident memory minus the native heap, the two cases above need
budgets of about 5 to 6 GiB and about 16 GiB; these are estimates, so read the
peak of `broccoli_plugin_wasm_memory_bytes`, summed over plugins, under load in
a rehearsal and set the budget above it. The operator runbook's "Sizing server memory" section says
how to set it.

## Login

Argon2 runs on its own threads (`utils/hash.rs`), one per core, never on tokio's
blocking pool, so a plugin flood cannot delay login.

## Settings

`plugin.max_concurrent_calls`, `plugin.memory_budget` and
`plugin.call_timeout_secs` are the only knobs; the first two size themselves.
The timer lease is the call timeout plus `LEASE_MARGIN` (30 s). A setting no
binary reads, such as a key that used to tune pools or fan-out, is ignored and
named in one warning at boot (`common::config::warn_unknown_keys`).

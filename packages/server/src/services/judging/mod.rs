//! The judging lifecycle: the one owner of every state transition of a
//! submission, its judgements and a code run.
//!
//! # Dispatch units
//!
//! The dispatcher judges two kinds of rows, [`Unit::Judgement`]
//! (`submission_judgement`) and [`Unit::CodeRun`] (`code_run`). Both carry the
//! same dispatch columns: `status`, `judge_epoch`, `owner_server_id`,
//! `lease_heartbeat_at`, `leased_at` and `dispatch_retries`. A submission is
//! never dispatched itself: its current judgement is.
//!
//! ```text
//!            claim                 plugin writes / dispatch failure
//!  Queued ─────────▶ Pending ─▶ Compiling ─▶ Running ─────────────▶ Judged | CompilationError | SystemError
//!    ▲                  │            │           │                         (finalized)
//!    │   requeue        │            │           │                              │
//!    └──────────────────┴────────────┴───────────┘                              │
//!    │      (released, abandoned with retries left)     exhaust ─▶ SystemError  │
//!    └───────────────────────────────────────────────────────────────────────────┘
//!                 system-error retry (current judgement, SystemError only)
//! ```
//!
//! * **claim** (`Queued` → `Pending`) is the only way into flight. It stamps
//!   the claiming server as owner and both lease columns with the database
//!   clock. Only the claim fiber claims, so the in-flight cap and dispatcher
//!   admission apply to every dispatch, first or retried.
//! * **plugin writes** move an in-flight unit to `Compiling`/`Running` or
//!   finalize it, fenced on the unit id and its epoch, and on the unit still
//!   being open: `is_finalized = FALSE` for a judgement, an in-flight status
//!   for a code run.
//! * **requeue** (in flight or finalized `SystemError` → `Queued`) gives the
//!   unit a fresh epoch, clears its output, its owner and its lease, and
//!   deletes its results. Every recovery is a requeue: a server releasing its
//!   own work ([`release_leases`]), a lapsed lease or a stuck job
//!   (`reclaim_abandoned`) and a system-error retry
//!   (`retry_system_errors`).
//! * **exhaust** finalizes an abandoned unit as `SystemError` once its
//!   dispatch-retry budget is spent and dead-letters it.
//!
//! A judgement additionally moves between current and non-current through
//! `open_judgement` (rejudge), `apply_judgement` and
//! `discard_judgement`. A submission and its first judgement are inserted
//! together by [`create_submission`], so every submission has a current
//! judgement from the moment it exists.
//!
//! # Claim wake-ups
//!
//! A trigger on both unit tables notifies claim fibers from the transaction
//! that queues a unit or takes one out of flight (see `notify`), so the
//! claim fiber reacts to every transition above without any of them sending
//! a statement of its own.
//!
//! # The submission row is a cache of its current judgement
//!
//! `submission.status`, `judge_epoch` and the judged-output columns are a
//! projection of the current judgement, rewritten from it in the same
//! statement or transaction as every transition of that judgement (see
//! `mirror`). Nothing else writes them. The one projection that waits is a
//! system error the system-error retry may still re-judge: the submission
//! keeps showing the attempt until `retry_system_errors` requeues it or
//! confirms it, so a terminal status the submission shows is final.
//!
//! # Epochs
//!
//! A judge epoch is the fencing token of one dispatch of one unit and names
//! the attempt its results belong to; applying a judgement keeps its epoch
//! (see `apply_judgement`). Every judgement epoch is allocated from `submission.max_judge_epoch`, bumped in
//! SQL inside an UPDATE of the submission row, so concurrent allocators for
//! one submission serialize on its row lock and two judgements of a
//! submission never share an epoch. A code run has one row per run, so its
//! own `judge_epoch` is its allocator. Epochs are never computed in Rust.
//!
//! # Retry budgets
//!
//! `RetryBudget` is the one rule for every budget: another retry is allowed
//! while fewer than `max` retries were spent. A unit's `dispatch_retries`
//! counts requeues after it was abandoned (budget `max_dispatch_retries`);
//! a submission's `system_error_retries` counts system-error retries since
//! the last rejudge (budget `max_system_error_retries`). Only a failure of
//! judging the submission spends it. A system error's class is decided where
//! the failure is observed and recorded with it, never read back from its
//! error code (see `fault`). An attempt the platform lost (the queue was
//! unreachable or lost an operation, or no worker could run it) is never
//! finalized: it goes back to the queue for free. A failure every attempt
//! repeats (a refusal, a checker that fails, a problem its plugin says
//! cannot be judged) stands at once: the judgement records it
//! (`error_stands`), the retry never re-judges it and the submission shows
//! it. A judging failure whose budget is spent is confirmed the same way.
//!
//! # Locks
//!
//! Rows are locked in one order: a submission, then its judgements, then
//! dead letters. A statement that touches many rows takes them in id order
//! and skips busy ones (`SKIP LOCKED`), so no two transitions can wait on
//! each other in a cycle.

mod budget;
mod dispatch;
mod fault;
mod inputs;
mod notify;
mod open;
mod plugin_writes;
mod unit;

#[cfg(test)]
#[allow(clippy::disallowed_methods)] // Fixtures are stamped with real time.
pub(crate) mod tests;

pub(crate) use budget::RetryBudget;
pub use dispatch::{
    Dispatch, DispatchedUnit, LiveDispatches, LiveUnit, NotOwned, Progress, Waiting,
};
#[cfg(test)]
pub(crate) use fault::SystemErrorClass;
pub(crate) use fault::{CallEnd, DispatchFailure};
pub use fault::{DispatchFault, DispatchFaults};
pub use inputs::RESTORING;
#[cfg(test)]
pub(crate) use inputs::expected::install as install_inputs_triggers;
pub(crate) use inputs::stamp_inputs_version;
pub use notify::CLAIM_CHANNEL;
pub(crate) use notify::ClaimWake;
pub use notify::QUEUED as QUEUED_WAKE;
#[cfg(test)]
pub(crate) use notify::expected::install as install_claim_notify;
pub use open::create_submission;
pub(crate) use open::{
    ApplyJudgement, DiscardJudgement, OpenJudgement, apply_final_replacements, apply_judgement,
    apply_when_final, discard_judgement, open_judgement,
};
pub(crate) use plugin_writes::{
    SqlBindSink, as_recorded, code_run_write, code_run_write_fence, judgement_write, write_fence,
};
pub(crate) use unit::{
    Abandoned, ClaimLimit, Claimed, ClaimedJudgement, ClaimedUnit, claim_code_runs,
    claim_judgements, claim_rejudges, fail_dispatch, reclaim_abandoned, resolve_if_settled,
    retry_system_errors, retry_undecided,
};
pub(crate) use unit::{DispatchFailed, SystemErrorPass, system_error};
pub use unit::{Unit, UnitCounts, refresh_leases, release_leases};

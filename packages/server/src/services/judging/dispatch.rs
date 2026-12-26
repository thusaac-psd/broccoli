//! The dispatch a plugin call works for.
//!
//! The host hands a judgement or code run to the plugin that provides its
//! contest type ([`Dispatch`]). That plugin call, the calls nested in it and
//! the detached callbacks it starts carry the dispatch in their call locals,
//! and every plugin write to a judgement or code run is checked against it
//! ([`Dispatch::owned`]): a plugin writes only the unit its own call was
//! dispatched with. A write outside a dispatch, from another plugin of the
//! call tree (a checker or an evaluator), or naming another unit is refused
//! before it reaches the database. The database fence then refuses a write of
//! a dispatch that has since lost its unit (see [`super::write_fence`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use plugin_core::executor::CallLocals;

use super::fault::DispatchFaults;
use super::unit::Unit;

/// The unit a dispatch hands its plugin, at the epoch it was claimed under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DispatchedUnit {
    Judgement {
        submission_id: i32,
        judgement_id: i32,
        judge_epoch: i32,
    },
    CodeRun {
        code_run_id: i32,
        judge_epoch: i32,
    },
}

impl DispatchedUnit {
    fn kind(self) -> Unit {
        match self {
            Self::Judgement { .. } => Unit::Judgement,
            Self::CodeRun { .. } => Unit::CodeRun,
        }
    }

    /// The row id and epoch the lease of this unit is refreshed by.
    fn lease(self) -> (i32, i32) {
        match self {
            Self::Judgement {
                judgement_id,
                judge_epoch,
                ..
            } => (judgement_id, judge_epoch),
            Self::CodeRun {
                code_run_id,
                judge_epoch,
            } => (code_run_id, judge_epoch),
        }
    }
}

/// The units this server works on: a unit is live from the moment its claim
/// takes it ([`LiveDispatches::enter`], before anything about its dispatch
/// can wait) until its [`LiveUnit`] is dropped, which the [`Dispatch`] built
/// from it holds until its last clone (the contest call and every detached
/// session it started hold one) is dropped. The lease refresh keeps exactly
/// these units' leases fresh, so a unit this server owns but no longer works
/// on (its task panicked or was lost) lapses and is stolen instead of being
/// kept alive by a server that never finishes it, and a unit whose dispatch
/// is still preparing or waiting for a dispatcher permit keeps its lease. A
/// live unit that makes no progress for too long ([`Progress`]) is wedged and
/// loses its lease the same way.
#[derive(Clone, Debug, Default)]
pub struct LiveDispatches(Arc<Mutex<HashMap<DispatchedUnit, Live>>>);

#[derive(Debug, Default)]
struct Live {
    holders: usize,
    progress: Progress,
}

/// When a live unit last moved: an operation of its started or finished, or
/// something it waited its turn for was granted. While it waits its turn (a
/// dispatcher permit, a fan-out slot, a worker for a queued operation) it is
/// never idle, however long the queue: the fleet is busy with other work, and
/// taking the unit back would only put it at the end of the same queue.
///
/// Kept in memory on this server's monotonic clock and read by the lease
/// refresh, so a result costs the database nothing.
#[derive(Clone, Debug, Default)]
pub struct Progress(Arc<Mutex<ProgressState>>);

#[derive(Debug)]
struct ProgressState {
    last: Instant,
    waits: usize,
    /// It was reported as wedged since it last moved.
    reported: bool,
}

impl Default for ProgressState {
    fn default() -> Self {
        Self {
            last: Instant::now(),
            waits: 0,
            reported: false,
        }
    }
}

/// A unit waiting its turn; dropping it ends the wait, which is progress.
#[derive(Debug)]
pub struct Waiting(Progress);

impl Progress {
    /// The unit moved now.
    pub fn moved(&self) {
        let mut state = self.state();
        state.last = Instant::now();
        state.reported = false;
    }

    /// The unit waits its turn until the returned guard is dropped.
    pub fn wait(&self) -> Waiting {
        self.state().waits += 1;
        Waiting(self.clone())
    }

    /// How long the unit has not moved at `now`, or `None` while it waits its
    /// turn.
    fn idle(&self, now: Instant) -> Option<Duration> {
        let state = self.state();
        (state.waits == 0).then(|| now.saturating_duration_since(state.last))
    }

    /// Whether this is the first report of the unit as wedged since it last
    /// moved.
    fn report(&self) -> bool {
        !std::mem::replace(&mut self.state().reported, true)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, ProgressState> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.moved();
        self.0.state().waits -= 1;
    }
}

impl LiveDispatches {
    /// Makes `unit` live until the returned entry is dropped. `needs_loaded`
    /// says whether this replica had every plugin the unit needs loaded when
    /// it claimed it (see [`Dispatch::missing_plugin`]).
    pub fn enter(&self, unit: DispatchedUnit, needs_loaded: bool) -> LiveUnit {
        let progress = {
            let mut units = self.units();
            let live = units.entry(unit).or_default();
            live.holders += 1;
            live.progress.clone()
        };
        LiveUnit {
            live: self.clone(),
            unit,
            progress,
            needs_loaded,
            needed: None,
        }
    }

    /// The ids and epochs of the live units of `kind` whose lease this server
    /// keeps at `now`, as two parallel lists: every one but those idle for
    /// `max_idle` or more ([`Progress`]), which are wedged. `None` never calls
    /// a unit wedged.
    pub(crate) fn leases(
        &self,
        kind: Unit,
        now: Instant,
        max_idle: Option<Duration>,
    ) -> (Vec<i32>, Vec<i32>) {
        self.units()
            .iter()
            .filter(|(unit, _)| unit.kind() == kind)
            .filter(|(unit, live)| {
                let wedged = max_idle
                    .zip(live.progress.idle(now))
                    .filter(|(max, idle)| idle >= max);
                if let Some((_, idle)) = wedged
                    && live.progress.report()
                {
                    tracing::warn!(
                        ?unit,
                        idle_secs = idle.as_secs(),
                        "Judging work makes no progress; its lease lapses so it is taken back"
                    );
                }
                wedged.is_none()
            })
            .map(|(unit, _)| unit.lease())
            .unzip()
    }

    fn units(&self) -> std::sync::MutexGuard<'_, HashMap<DispatchedUnit, Live>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A unit's place in [`LiveDispatches`]; dropping it leaves.
#[derive(Debug)]
pub struct LiveUnit {
    live: LiveDispatches,
    unit: DispatchedUnit,
    progress: Progress,
    needs_loaded: bool,
    /// The keys the unit needs (`providers::Needs`), when the claim knows
    /// them: a plugin the dispatch reaches for outside them is not one the
    /// unit waits for (see [`Dispatch::missing_plugin`]).
    needed: Option<Vec<(crate::providers::Provided, String)>>,
}

impl LiveUnit {
    /// The unit needs exactly `needs`.
    pub fn needing(mut self, needs: crate::providers::Needs<'_>) -> Self {
        self.needed = Some(
            needs
                .each()
                .into_iter()
                .map(|(kind, key)| (kind, key.to_string()))
                .collect(),
        );
        self
    }

    pub fn unit(&self) -> DispatchedUnit {
        self.unit
    }

    /// When the unit last moved, for what drives it.
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    /// Whether every plugin the unit needs was loaded here when it was
    /// claimed.
    pub fn needs_loaded(&self) -> bool {
        self.needs_loaded
    }
}

impl Drop for LiveUnit {
    fn drop(&mut self) {
        let mut units = self.live.units();
        if let Some(live) = units.get_mut(&self.unit) {
            live.holders -= 1;
            if live.holders == 0 {
                units.remove(&self.unit);
            }
        }
    }
}

/// One dispatch: the plugin it went to, the unit it carries and the faults
/// its operations meet. Clones share the faults, and the unit stays live
/// ([`LiveDispatches`]) while any clone exists.
#[derive(Clone, Debug)]
pub struct Dispatch(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    owner: String,
    faults: DispatchFaults,
    live: LiveUnit,
}

/// The [`Dispatch`] a call tree's [`CallLocals`] hold.
#[derive(Default)]
struct CallDispatch(Option<Dispatch>);

/// Why a plugin write was refused before it reached the database.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotOwned {
    #[error("this call was not dispatched with a judgement or code run")]
    NoDispatch,
    #[error("this call's dispatch belongs to another plugin")]
    OtherPlugin,
    #[error("this call was dispatched with another judgement or code run")]
    OtherUnit,
}

impl Dispatch {
    /// A dispatch of the live unit `live` to `owner`, recording into
    /// `faults`; the unit stays live until its last clone is dropped.
    pub fn new(owner: &str, live: LiveUnit, faults: DispatchFaults) -> Self {
        Self(Arc::new(Inner {
            owner: owner.to_string(),
            faults,
            live,
        }))
    }

    pub fn owner(&self) -> &str {
        &self.0.owner
    }

    pub fn unit(&self) -> DispatchedUnit {
        self.0.live.unit
    }

    /// When this dispatch's unit last moved ([`Progress`]).
    pub fn progress(&self) -> &Progress {
        &self.0.live.progress
    }

    /// The faults this dispatch's operations met.
    pub fn faults(&self) -> &DispatchFaults {
        &self.0.faults
    }

    /// Records that a plugin the dispatch reached for did not resolve here
    /// (`unresolved`), as `judging::fault::missing_plugin` decides: handed
    /// back when the unit needs it and an enabled plugin provides it (it is
    /// reloading, was unloaded since, or another replica has it); standing
    /// when no enabled plugin provides it, or when the unit does not need it
    /// at all, since parking never waits for a key outside its needs.
    pub fn missing_plugin(&self, unresolved: &crate::providers::Unresolved) {
        let recorded = super::fault::missing_plugin(
            self.0.live.needs_loaded,
            self.0.live.needed.as_deref(),
            unresolved,
        );
        self.0.faults.record(recorded.fault, recorded.message);
    }

    /// Fresh call locals for a plugin call made for this dispatch.
    pub fn call_locals(&self) -> Arc<CallLocals> {
        let locals: Arc<CallLocals> = Arc::default();
        locals.with(|d: &mut CallDispatch| d.0 = Some(self.clone()));
        locals
    }

    /// The dispatch of the plugin call tree running on this thread, if any.
    pub fn of_current_call() -> Option<Self> {
        plugin_core::executor::call_locals().and_then(|locals| Self::of(&locals))
    }

    fn of(locals: &CallLocals) -> Option<Self> {
        locals.with(|d: &mut CallDispatch| d.0.clone())
    }

    /// The running call's dispatch, when `plugin_id` owns it and it carries
    /// `unit`: the check every plugin write to a judgement or code run passes.
    pub(crate) fn owned(plugin_id: &str, unit: DispatchedUnit) -> Result<Self, NotOwned> {
        Self::of_current_call()
            .ok_or(NotOwned::NoDispatch)?
            .admits(plugin_id, unit)
    }

    /// This dispatch, when `plugin_id` owns it and it carries `unit`.
    pub(crate) fn admits(self, plugin_id: &str, unit: DispatchedUnit) -> Result<Self, NotOwned> {
        if self.owner() != plugin_id {
            return Err(NotOwned::OtherPlugin);
        }
        if self.unit() != unit {
            return Err(NotOwned::OtherUnit);
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::judging::DispatchFault;
    use common::worker::OperationFault;

    const UNIT: DispatchedUnit = DispatchedUnit::Judgement {
        submission_id: 1,
        judgement_id: 2,
        judge_epoch: 3,
    };

    const HOUR: Duration = Duration::from_secs(3600);

    /// Work that moves is never wedged however long ago it was claimed, nor
    /// is work that waits its turn; only a unit that does neither for the
    /// whole time loses its lease, and it keeps it again once it moves.
    #[test]
    fn only_work_that_neither_moves_nor_waits_loses_its_lease() {
        let live = LiveDispatches::default();
        let unit = live.enter(UNIT, true);
        let leased = |now, max_idle| live.leases(Unit::Judgement, now, max_idle).0 == [2];
        let later = Instant::now() + HOUR + Duration::from_secs(1);
        assert!(leased(Instant::now(), Some(HOUR)));
        assert!(!leased(later, Some(HOUR)), "idle for the whole time");
        assert!(leased(later, None), "no limit");

        let waiting = unit.progress().wait();
        let second = unit.progress().wait();
        assert!(leased(later, Some(HOUR)), "it waits its turn");
        drop(waiting);
        assert!(leased(later, Some(HOUR)), "it still waits for another");
        drop(second);
        assert!(!leased(Instant::now() + HOUR, Some(HOUR)));
        let last = unit.progress().state().last;
        assert!(
            leased(last + HOUR / 2, Some(HOUR)),
            "idle is measured from when it last moved"
        );
    }

    #[test]
    fn a_seeded_call_shares_the_dispatchs_faults() {
        let faults = DispatchFaults::default();
        let locals = Dispatch::new(
            "p",
            LiveDispatches::default().enter(UNIT, true),
            faults.clone(),
        )
        .call_locals();
        Dispatch::of(&locals)
            .expect("seeded")
            .faults()
            .record(OperationFault::OperationLost, "lost");
        assert_eq!(
            faults.get().map(|r| r.fault),
            Some(OperationFault::OperationLost.into())
        );
    }

    #[test]
    fn only_the_owner_writes_and_only_its_unit() {
        let dispatch = || {
            Dispatch::new(
                "p",
                LiveDispatches::default().enter(UNIT, true),
                DispatchFaults::default(),
            )
        };
        assert!(dispatch().admits("p", UNIT).is_ok());
        assert_eq!(
            dispatch().admits("checker", UNIT).unwrap_err(),
            NotOwned::OtherPlugin
        );
        for other in [
            DispatchedUnit::Judgement {
                submission_id: 1,
                judgement_id: 9,
                judge_epoch: 3,
            },
            DispatchedUnit::Judgement {
                submission_id: 1,
                judgement_id: 2,
                judge_epoch: 4,
            },
            DispatchedUnit::CodeRun {
                code_run_id: 2,
                judge_epoch: 3,
            },
        ] {
            assert_eq!(
                dispatch().admits("p", other).unwrap_err(),
                NotOwned::OtherUnit
            );
        }
        assert!(Dispatch::of(&CallLocals::default()).is_none());
    }

    /// A key the dispatch reaches for outside the unit's needs stands at
    /// once, whatever provides it: no parking waits for it, so a hand-back
    /// would come back forever. A key among the needs keeps the rule below.
    #[test]
    fn a_missing_plugin_outside_the_units_needs_stands() {
        use crate::providers::{Needs, Provided};
        let needs = Needs {
            contest_type: "t",
            problem_type: "p",
            checker_format: Some("testlib"),
            language: Some("python"),
            checker_language: Some("cpp"),
        };
        let recorded = |language: &str| {
            let faults = DispatchFaults::default();
            let dispatch = Dispatch::new(
                "p",
                LiveDispatches::default().enter(UNIT, true).needing(needs),
                faults.clone(),
            );
            dispatch.missing_plugin(&crate::providers::Unresolved {
                kind: Provided::Language,
                key: language.into(),
                provider: Some("languages".into()),
            });
            faults.get().expect("recorded")
        };
        assert_eq!(recorded("cpp").fault, DispatchFault::NotLoadedHere);
        assert_eq!(recorded("python").fault, DispatchFault::NotLoadedHere);
        let outside = recorded("rust");
        assert_eq!(outside.fault, DispatchFault::NotLoaded);
        assert!(
            outside
                .message
                .ends_with("and the work does not declare it as a need"),
            "{}",
            outside.message
        );
    }

    /// A plugin missing mid-dispatch hands the attempt back whenever an
    /// enabled plugin provides the key, however the unit was claimed: the
    /// unit waits, parked while its provider is loaded nowhere, for a
    /// replica that runs it. Only a key no enabled plugin provides, taken
    /// without one loaded, stands on its first attempt, naming the role and
    /// the key.
    #[test]
    fn a_missing_plugin_stands_only_when_no_enabled_plugin_provides_its_key() {
        use super::super::fault::SystemErrorClass;
        use broccoli_api_types::error::HostCode;
        let recorded = |needs_loaded: bool, provider: Option<&str>| {
            let faults = DispatchFaults::default();
            let dispatch = Dispatch::new(
                "p",
                LiveDispatches::default().enter(UNIT, needs_loaded),
                faults.clone(),
            );
            dispatch.missing_plugin(&crate::providers::Unresolved {
                kind: crate::providers::Provided::CheckerFormat,
                key: "lines".into(),
                provider: provider.map(str::to_string),
            });
            faults.get().expect("recorded")
        };
        for needs_loaded in [true, false] {
            let handed_back = recorded(needs_loaded, Some("checker-kit"));
            assert_eq!(handed_back.fault, DispatchFault::NotLoadedHere);
            assert_eq!(
                handed_back.message,
                "the checker plugin checker-kit for checker format \"lines\" \
                 is not loaded on this replica"
            );
        }
        assert_eq!(recorded(true, None).fault, DispatchFault::NotLoadedHere);
        let stands = recorded(false, None);
        assert_eq!(stands.fault, DispatchFault::NotLoaded);
        assert_eq!(
            SystemErrorClass::of_fault(stands.fault),
            SystemErrorClass::Stands
        );
        assert_eq!(stands.fault.code(), HostCode::NoProvider);
        assert_eq!(
            stands.message,
            "no checker plugin provides checker format \"lines\""
        );
    }
}

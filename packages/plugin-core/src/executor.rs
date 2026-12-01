//! How a plugin call runs.
//!
//! Every call names how it is admitted ([`CallOptions`]) and ends by a
//! deadline:
//!
//! - A top-level call of a [`CallKind`] waits, holding nothing but a queue
//!   entry, until its kind (and, on the request path, its plugin function)
//!   has room and a CPU token is free ([`crate::admission`]). Only then does it get a guest thread
//!   ([`crate::threads`]) and look up the plugin's pool, so a call queued
//!   across a reload runs on the new version.
//! - A lifecycle call (plugin `init`) needs room under its own small cap but
//!   no token: it is never shed and never queues behind either class.
//! - A nested call (a host function calling back into a plugin) skips
//!   admission, inheriting its parent's class and the earlier of both
//!   deadlines. Its parent is parked in that host function, holding no token;
//!   the nested call runs on a second guest thread (host functions
//!   `block_on`, which cannot nest on one thread) and takes a token back the
//!   way a resuming call does. Nesting is capped at [`MAX_DEPTH`], which cuts
//!   every call cycle off and bounds the guest threads one admitted call can
//!   hold, the threads the thread budget reserves for it.
//!
//! While guest code runs, the thread carries a call scope. A host function
//! that blocks wraps the blocking part in [`parked`], which gives the token
//! back for the duration and takes one back, ahead of every queued call, when
//! it returns. A call still queued at its deadline, or cancelled at it by the
//! deadline thread, fails with
//! [`PluginError::Unavailable`].

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::admission::{Admission, CallClass, CallKind, Capacity, Token};
use crate::error::PluginError;
use crate::memory::MemoryBudget;

/// Deepest nesting: a top-level call and the calls nested under it. The
/// deepest chain the host makes is three plugins long: an evaluator resolves
/// a checker (`checker:resolve`), whose checker compiles its own source
/// through a language plugin (`language:resolve`).
pub const MAX_DEPTH: u8 = 3;

/// How a call is admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Admit {
    Kind(CallKind, Instant),
    Nested,
}

/// How one call is admitted and when it must end. There is no default: every
/// call site states its kind and deadline, or that it is nested.
#[derive(Clone)]
pub struct CallOptions {
    admit: Admit,
    /// The [`CallLocals`] a top-level call's tree starts with (see
    /// [`CallOptions::with_locals`]).
    locals: Option<Arc<CallLocals>>,
}

impl std::fmt::Debug for CallOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallOptions")
            .field("admit", &self.admit)
            .field("seeded", &self.locals.is_some())
            .finish()
    }
}

impl CallOptions {
    /// A top-level call of `kind` that must end by `deadline`.
    pub fn new(kind: CallKind, deadline: Instant) -> Self {
        Self {
            admit: Admit::Kind(kind, deadline),
            locals: None,
        }
    }

    /// Start the call tree with `locals` instead of empty ones, so the caller
    /// shares state with the host functions the call runs (a nested call
    /// always shares its parent's).
    pub fn with_locals(self, locals: Arc<CallLocals>) -> Self {
        Self {
            locals: Some(locals),
            ..self
        }
    }

    /// A call the host makes on the request path: a visibility query or a
    /// request hook.
    pub fn interactive(deadline: Instant) -> Self {
        Self::new(CallKind::Request, deadline)
    }

    /// Any interactive call made for a request that changes something (see
    /// [`CallKind::Write`]).
    pub fn write(deadline: Instant) -> Self {
        Self::new(CallKind::Write, deadline)
    }

    /// A plugin HTTP route.
    pub fn route(deadline: Instant) -> Self {
        Self::new(CallKind::Route, deadline)
    }

    /// A contest call that waits in host functions for its judgement.
    pub fn judging(deadline: Instant) -> Self {
        Self::new(CallKind::Judging, deadline)
    }

    /// A background call that waits on no other plugin call: evaluators,
    /// detached callbacks, timers.
    pub fn background(deadline: Instant) -> Self {
        Self::new(CallKind::Work, deadline)
    }

    /// A hook dispatched off the request path.
    pub fn background_hook(deadline: Instant) -> Self {
        Self::new(CallKind::Hook, deadline)
    }

    /// A plugin lifecycle call (its `init`): needs no token, whatever the
    /// load.
    pub fn lifecycle(deadline: Instant) -> Self {
        Self::new(CallKind::Lifecycle, deadline)
    }

    /// The kind a top-level call is admitted as; `None` for a nested call,
    /// which inherits its parent's.
    pub fn kind(&self) -> Option<CallKind> {
        match self.admit {
            Admit::Kind(kind, _) => Some(kind),
            Admit::Nested => None,
        }
    }

    /// A call from inside a host function of a running call: inherits that
    /// call's class and deadline (bounded by the call timeout).
    pub fn nested() -> Self {
        Self {
            admit: Admit::Nested,
            locals: None,
        }
    }

    /// Whether this is a call from inside a host function of a running call.
    pub(crate) fn is_nested(&self) -> bool {
        matches!(self.admit, Admit::Nested)
    }
}

/// The admission and memory state every call of one server shares.
pub struct Executor {
    admission: Admission,
    threads: crate::threads::GuestThreads,
    budget: std::sync::Arc<MemoryBudget>,
}

impl Executor {
    pub fn new(capacity: Capacity, budget: std::sync::Arc<MemoryBudget>) -> Self {
        Self {
            admission: Admission::new(capacity),
            threads: Default::default(),
            budget,
        }
    }

    /// The threads guests run on.
    pub fn threads(&self) -> &crate::threads::GuestThreads {
        &self.threads
    }

    /// Sized from this host: `max_concurrent_calls` tokens (or the automatic
    /// count) and `memory_budget` bytes (or the automatic budget).
    pub fn for_this_host(max_concurrent_calls: Option<usize>, memory_budget: Option<u64>) -> Self {
        if let Some(tokens) = max_concurrent_calls
            && tokens < crate::admission::MIN_TOKENS
        {
            tracing::warn!(
                configured = tokens,
                used = crate::admission::MIN_TOKENS,
                "plugin.max_concurrent_calls is below one token per call class; raising it"
            );
        }
        Self::new(
            Capacity::for_config(max_concurrent_calls),
            MemoryBudget::for_this_host(memory_budget),
        )
    }

    /// One shared executor sized from this host, for test doubles that
    /// never run guests themselves.
    pub fn shared_for_tests() -> &'static Executor {
        static SHARED: std::sync::LazyLock<Executor> =
            std::sync::LazyLock::new(|| Executor::for_this_host(None, None));
        &SHARED
    }

    pub fn admission(&self) -> &Admission {
        &self.admission
    }

    pub fn budget(&self) -> &std::sync::Arc<MemoryBudget> {
        &self.budget
    }
}

/// State a top-level call shares with the calls nested in it, one value per
/// type, created on first use and dropped when the last call of the tree
/// ends. Host functions keep per-call resources here (see [`call_locals`]).
#[derive(Default)]
pub struct CallLocals {
    slots: Mutex<HashMap<TypeId, Box<dyn Any + Send>>>,
}

impl CallLocals {
    /// Run `f` on this call tree's `T`, created with `Default` on first use.
    /// `f` runs under the tree's lock, so it must not block.
    pub fn with<T: Default + Send + 'static, R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let slot = slots
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(T::default()));
        f(slot
            .downcast_mut::<T>()
            .expect("a slot holds the type it is keyed by"))
    }
}

/// Why a call tree could not be served, as its host functions marked it
/// ([`fail_unavailable`], [`fail_database_unavailable`]).
#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum MarkedUnavailable {
    #[default]
    No,
    /// The host could not serve it right now (busy, cut at its deadline).
    Busy,
    /// The plugin's own SQL found no connection or permit free in time: the
    /// plugin's contention, not the host database's. It outranks `Busy`.
    SqlBusy,
    /// The host's database answered, but every connection to it was in use.
    /// It outranks `Busy`: the saturated pool is why the host could not serve.
    DatabaseBusy,
    /// The host's database was unreachable. It outranks the others: it is
    /// the cause, whatever else the call then met.
    Database,
}

impl MarkedUnavailable {
    fn mark(cause: MarkedUnavailable) {
        if let Some(locals) = call_locals() {
            locals.with(|marked: &mut MarkedUnavailable| *marked = (*marked).max(cause));
        }
    }
}

/// Mark the call running on this thread as one the host could not serve right
/// now. A host function calls this before it traps the guest; the call then
/// fails with [`PluginError::Unavailable`] instead of an execution error, so
/// callers answer it as "try again".
pub fn fail_unavailable() {
    MarkedUnavailable::mark(MarkedUnavailable::Busy);
}

/// Mark the call running on this thread as one the host could not serve
/// because its database is unreachable. The call then fails with
/// [`PluginError::DatabaseUnavailable`], whatever else marked it, so callers
/// answer it as the database's outage rather than the plugin's.
pub fn fail_database_unavailable() {
    MarkedUnavailable::mark(MarkedUnavailable::Database);
}

/// Mark the call running on this thread as one whose own SQL found no
/// plugin SQL connection or permit free in time. The call then fails with
/// [`PluginError::SqlBusy`] unless the host's database was found saturated or
/// unreachable too: the plugin's contention, which is not a host outage.
pub fn fail_sql_busy() {
    MarkedUnavailable::mark(MarkedUnavailable::SqlBusy);
}

/// Mark the call running on this thread as one the host could not serve
/// because every connection to its database was in use. The call then fails
/// with [`PluginError::DatabaseBusy`], unless its database was also found
/// unreachable, so callers answer it as the database's saturated pool.
pub fn fail_database_busy() {
    MarkedUnavailable::mark(MarkedUnavailable::DatabaseBusy);
}

/// The state shared by the call running on this thread and the calls nested
/// in it; `None` outside a plugin call.
pub fn call_locals() -> Option<Arc<CallLocals>> {
    SCOPE.with(|scope| scope.borrow().as_ref().map(|s| s.locals.clone()))
}

/// What the thread running a guest knows about its call.
struct CallScope {
    /// The plugin whose guest the call runs.
    plugin_id: Arc<str>,
    admission: Option<Admission>,
    /// The liveness of the instance pool the guest runs on.
    instance: crate::pool::Liveness,
    class: Option<CallClass>,
    deadline: Instant,
    depth: u8,
    locals: Arc<CallLocals>,
    /// Held while guest code runs; `None` while parked, and always for a
    /// lifecycle call.
    token: Option<Token>,
}

thread_local! {
    static SCOPE: RefCell<Option<CallScope>> = const { RefCell::new(None) };
}

/// The parent a nested call inherits from.
#[derive(Clone)]
pub(crate) struct Parent {
    pub class: Option<CallClass>,
    pub deadline: Instant,
    pub depth: u8,
    pub locals: Arc<CallLocals>,
}

/// The call running on this thread, if any.
pub(crate) fn current_parent() -> Option<Parent> {
    SCOPE.with(|scope| {
        scope.borrow().as_ref().map(|s| Parent {
            class: s.class,
            deadline: s.deadline,
            depth: s.depth,
            locals: s.locals.clone(),
        })
    })
}

/// Whether the instance the call running on this thread runs on was retired
/// since the call started: its plugin was unloaded. The host refuses every
/// host function such a call makes. `false` outside a plugin call.
pub fn instance_retired() -> bool {
    current_instance().is_some_and(|instance| !instance.is_live())
}

/// The liveness of the instance the call running on this thread runs on;
/// `None` outside a plugin call.
pub fn current_instance() -> Option<crate::pool::Liveness> {
    SCOPE.with(|scope| scope.borrow().as_ref().map(|s| s.instance.clone()))
}

/// The plugin whose guest the call running on this thread runs, if any.
pub fn current_plugin_id() -> Option<Arc<str>> {
    SCOPE.with(|scope| scope.borrow().as_ref().map(|s| s.plugin_id.clone()))
}

/// The deadline of the call running on this thread, if any. The host's result
/// waits (`get_next_evaluate_result`, `get_next_operation_result`) end at it;
/// its database waits are bounded by the statement timeout.
pub fn current_deadline() -> Option<Instant> {
    SCOPE.with(|scope| scope.borrow().as_ref().map(|s| s.deadline))
}

/// Installs a call's scope on this thread; restores the previous one on drop,
/// including while unwinding.
pub(crate) struct ScopeGuard {
    previous: Option<CallScope>,
}

pub(crate) struct NewScope {
    pub plugin_id: Arc<str>,
    pub admission: Option<Admission>,
    pub instance: crate::pool::Liveness,
    pub class: Option<CallClass>,
    pub deadline: Instant,
    pub depth: u8,
    pub locals: Arc<CallLocals>,
    pub token: Option<Token>,
}

impl ScopeGuard {
    pub(crate) fn enter(new: NewScope) -> Self {
        let scope = CallScope {
            plugin_id: new.plugin_id,
            admission: new.admission,
            instance: new.instance,
            class: new.class,
            deadline: new.deadline,
            depth: new.depth,
            locals: new.locals,
            token: new.token,
        };
        let previous = SCOPE.with(|s| s.borrow_mut().replace(scope));
        Self { previous }
    }
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        let ended = SCOPE.with(|s| std::mem::replace(&mut *s.borrow_mut(), self.previous.take()));
        // The token is released after the thread-local is restored: its drop
        // takes the admission lock.
        drop(ended);
    }
}

/// Run `wait`, a host function's blocking part, with this thread's call
/// parked: its token is free for other calls until `wait` returns, then it
/// takes one back ahead of every queued call. Outside a call (or in a
/// lifecycle call, which holds no token) it just runs `wait`.
pub fn parked<R>(wait: impl FnOnce() -> R) -> R {
    let _parked = Parked::enter();
    wait()
}

/// A parked call; see [`parked`]. Takes the token back on drop, except while
/// unwinding, when the call is ending anyway.
#[must_use = "the call resumes when this is dropped"]
pub struct Parked {
    resume: Option<(Admission, CallClass, Instant)>,
}

impl Parked {
    pub fn enter() -> Self {
        let released = SCOPE.with(|scope| {
            let mut scope = scope.borrow_mut();
            let scope = scope.as_mut()?;
            let token = scope.token.take()?;
            Some((token, scope.admission.clone()?, scope.deadline))
        });
        let resume = released.map(|(token, admission, deadline)| {
            let class = token.class();
            drop(token);
            (admission, class, deadline)
        });
        Self { resume }
    }
}

impl Drop for Parked {
    fn drop(&mut self) {
        let Some((admission, class, deadline)) = self.resume.take() else {
            return;
        };
        if std::thread::panicking() {
            return;
        }
        // At the deadline the token is not worth waiting for: the guest is
        // cancelled as soon as it runs.
        let token = admission.resume(class, deadline);
        SCOPE.with(|scope| {
            if let Some(scope) = scope.borrow_mut().as_mut() {
                scope.token = token;
            }
        });
    }
}

/// Resolve `options` for a call starting now: the admission class, the
/// deadline and the nesting depth. `call_timeout` bounds a nested call.
pub(crate) fn resolve(
    options: CallOptions,
    call_timeout: Duration,
    plugin_id: &str,
    func_name: &str,
) -> Result<Resolved, PluginError> {
    match options.admit {
        Admit::Kind(kind, deadline) => Ok(Resolved {
            queue: Some(kind),
            class: kind.class(),
            deadline,
            depth: 1,
            locals: options.locals.unwrap_or_default(),
        }),
        Admit::Nested => {
            let parent = current_parent().ok_or_else(|| {
                PluginError::Internal(format!(
                    "nested call to '{func_name}' on plugin '{plugin_id}' outside a plugin call"
                ))
            })?;
            if parent.depth >= MAX_DEPTH {
                return Err(PluginError::NestingTooDeep {
                    plugin_id: plugin_id.to_string(),
                    func_name: func_name.to_string(),
                    max_depth: MAX_DEPTH,
                });
            }
            Ok(Resolved {
                queue: None,
                class: parent.class,
                deadline: parent.deadline.min(Instant::now() + call_timeout),
                depth: parent.depth + 1,
                locals: parent.locals,
            })
        }
    }
}

#[derive(Clone)]
pub(crate) struct Resolved {
    /// The kind to admit as; `None` (a nested call) skips admission.
    pub queue: Option<CallKind>,
    /// The class guest code runs as, for parking and resuming; `None` for a
    /// lifecycle call, which never holds a token.
    pub class: Option<CallClass>,
    pub deadline: Instant,
    pub depth: u8,
    /// The top-level call's [`CallLocals`], shared by its nested calls.
    pub locals: Arc<CallLocals>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(locals: Arc<CallLocals>, depth: u8) -> ScopeGuard {
        ScopeGuard::enter(NewScope {
            plugin_id: "p".into(),
            admission: None,
            instance: Default::default(),
            class: None,
            deadline: Instant::now() + Duration::from_secs(60),
            depth,
            locals,
            token: None,
        })
    }

    #[test]
    fn a_nested_call_shares_its_parents_call_locals() {
        assert!(call_locals().is_none(), "no call, no locals");
        let top = scope(Arc::default(), 1);
        call_locals().unwrap().with(|n: &mut u32| *n += 1);
        let nested = resolve(CallOptions::nested(), Duration::from_secs(60), "p", "f")
            .expect("a nested call");
        drop(top);
        let _nested = scope(nested.locals, nested.depth);
        assert_eq!(call_locals().unwrap().with(|n: &mut u32| *n), 1);
    }

    #[test]
    fn top_level_calls_get_their_own_call_locals() {
        let options = CallOptions::background(Instant::now() + Duration::from_secs(60));
        let a = resolve(options.clone(), Duration::from_secs(60), "p", "f").unwrap();
        let b = resolve(options, Duration::from_secs(60), "p", "f").unwrap();
        a.locals.with(|n: &mut u32| *n = 7);
        assert_eq!(b.locals.with(|n: &mut u32| *n), 0);
    }

    #[test]
    fn a_top_level_call_can_start_with_the_callers_locals() {
        let seeded: Arc<CallLocals> = Arc::default();
        seeded.with(|n: &mut u32| *n = 3);
        let options = CallOptions::background(Instant::now() + Duration::from_secs(60))
            .with_locals(seeded.clone());
        let call = resolve(options, Duration::from_secs(60), "p", "f").unwrap();
        call.locals.with(|n: &mut u32| *n += 1);
        assert_eq!(seeded.with(|n: &mut u32| *n), 4);
    }
}

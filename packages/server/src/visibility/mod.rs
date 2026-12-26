//! Per-viewer reachability kernel. Every contest-scoped read and write
//! resolves through here.

use std::collections::{HashMap, HashSet};

mod decision;
mod host_rules;
mod mask;
mod memo;
mod plugin_query;
mod shapes;
mod subject;
mod visible;

pub use decision::{Decision, FieldMask};
pub(crate) use host_rules::{HostScopes, clarifications_rule_10_shows, host_decide};
pub use mask::apply_mask;
pub use memo::PluginAnswers;
pub(crate) use memo::ResourceState;
pub use plugin_query::ResourceScope;
pub(crate) use plugin_query::{ResourceContest, query_plugins};
pub use subject::{Action, ProblemScope, Resource, Subject};
pub use visible::{Governed, Visible};

use crate::error::AppError;
use crate::state::AppState;

/// Best-effort single contest scope for a batch of resources, used ONLY as
/// `QueryContext.contest_id` - a HINT for plugins, never authoritative for
/// any individual resource. See [`resource_contest_id`] for the
/// authoritative, per-resource value that actually lands in each
/// `QueryResource.contest_id` on the wire; never use this function's result
/// as a stand-in for per-resource scope.
///
/// `Resource` does not uniformly carry a contest id (`Submission` and
/// `Clarification` do not - resolving those needs a DB round trip, which
/// this function deliberately does not do, unlike [`resource_contest_id`]),
/// so this only looks at the variants that do carry one directly:
/// `Contest`, and the problem parts (`Problem`/`Sample`/`Attachment`, see
/// [`Resource::problem_scope`]) with an explicit `contest_id`. Returns
/// `None` when the batch references zero or more than one distinct contest
/// this way - guessing one contest out of several would be a wrong signal
/// to hand a plugin, so "no single scope" is reported as `None` rather than
/// picked arbitrarily.
fn contest_scope(resources: &[Resource]) -> Option<i32> {
    let ids: HashSet<i32> = resources
        .iter()
        .filter_map(|r| match r {
            Resource::Contest(id) => Some(*id),
            _ => r.problem_scope().and_then(|scope| scope.contest_id),
        })
        .collect();
    if ids.len() == 1 {
        ids.into_iter().next()
    } else {
        None
    }
}

/// Resolve `resource`'s AUTHORITATIVE contest scope, stamped onto its own
/// `QueryResource.contest_id` on the wire - see that field's doc comment
/// (`packages/broccoli-types/src/types/visibility.rs`) for why this is
/// distinct from, and takes precedence over, the batch-level
/// `QueryContext.contest_id` hint computed by [`contest_scope`]. A batch
/// spanning several contests at once (e.g. a submission list mixing
/// submissions from more than one contest) is losslessly expressible this
/// way, where a single batch-level value could not represent it.
///
/// `scopes` is what `host_decide` resolved for this same `decide_batch`
/// call. Its `submission_contest_ids` (`submission_id ->
/// submission.contest_id`) has a key for every `Resource::Submission` passed
/// in by the time this runs.
///
/// Its `clarification_contest_ids` is the analogue for `Resource::
/// Clarification` (`clarification_id -> clarification.contest_id`). Unlike a
/// submission, a clarification's `contest_id` column is never null - it
/// belongs to exactly one contest, always - so a `Resource::Clarification`
/// that `host_decide` resolved always reports that contest: a real,
/// single-valued `contest_id` exists and is knowable, so `None` would be
/// wrong, not merely imprecise. It differs from a standalone problem part's principled
/// `None` below in exactly this way - a clarification has ONE contest, a
/// problem read outside any contest can sit in zero, one, or many. A miss in this map
/// (the id absent as a key) can only mean this resource was never a host
/// `Deny` target that reached here in the first place, as for submissions.
///
/// The problem parts (`Problem`, `Sample` and `Attachment`) carry their
/// request scope inline: `Some(contest_id)` when the request came through
/// that contest's problem routes, `None` when it came through the
/// standalone problem routes. A sample or an attachment is a part of its
/// problem, so it reports exactly the scope its problem would. `None` here
/// is not a lost value: a standalone request is genuinely not scoped to
/// one contest (a problem can sit in zero, one or many contests).
fn resource_contest_id(resource: &Resource, scopes: &HostScopes) -> Option<i32> {
    match resource {
        Resource::Contest(id) => Some(*id),
        Resource::Submission(id) => scopes.submission_contest_ids.get(id).copied().flatten(),
        Resource::Clarification(id) => scopes.clarification_contest_ids.get(id).copied(),
        Resource::Problem { .. } | Resource::Sample { .. } | Resource::Attachment { .. } => {
            resource.problem_scope().and_then(|scope| scope.contest_id)
        }
    }
}

/// The digest of the rows the batch read for `resource` in `contest_id`:
/// its submission row, its contest row and the subject's registration there.
fn resource_state(
    resource: &Resource,
    contest_id: Option<i32>,
    scopes: &HostScopes,
) -> ResourceState {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if let Resource::Submission(id) = resource {
        scopes.submission_states.get(id).hash(&mut h);
    }
    if let Some(c) = contest_id {
        scopes.contest_states.get(&c).hash(&mut h);
        scopes.participation.get(&c).hash(&mut h);
    }
    ResourceState(h.finish())
}

/// One kernel per HTTP request, for exactly one `Subject`.
///
/// Owns a memo of every `(Action, Resource)` decision already computed this
/// request, so a problem-list render that asks about the same resource
/// twice - or a `decide` call that repeats an earlier `decide_batch` call's
/// resource - costs at most one host-rule evaluation and, barring a
/// concurrent race (see below), one plugin crossing per distinct resource,
/// not one per call.
///
/// The memo key is `(Action, Resource)`, with no `Subject` component. That
/// is only sound because `Subject` is fixed for this kernel's entire
/// lifetime: it is consumed once by [`Self::new`], not accepted per call by
/// [`Self::decide`] or [`Self::decide_batch`] - so there is no way to drive
/// one kernel with two different subjects and have the second silently get
/// back the first one's cached decision. That would otherwise be a
/// cross-user authorization leak with no error and no failing test; making
/// it a compile error instead (there is no `subject` parameter to pass a
/// second, different value to) is the same kind of structural guarantee
/// `Decision::meet` gives against widening and `Visible<T>` gives against
/// bypassing the kernel altogether. Construct a fresh kernel per request,
/// alongside the request's authenticated viewer; never store one in
/// `AppState` or anywhere longer-lived than a request, and never share one
/// across subjects.
///
/// The memo is `tokio::sync::Mutex`-guarded, not `RefCell`: the kernel is
/// held across `.await` points (both `host_decide` and `query_plugins` are
/// async) and must stay `Send` to be usable from an axum handler.
///
/// "At most one plugin crossing per distinct resource" holds for
/// sequential use of a kernel. Two concurrent calls on the SAME kernel
/// (e.g. two branches of a `tokio::join!` in one handler, both asking about
/// the same resource) can each miss the memo before either has written
/// back, and both then call `query_plugins` for that resource - this is
/// redundant (an extra WASM crossing) but not incorrect: both calls `meet`
/// the same host decision with the same plugin answer and store the
/// identical final `Decision`, just twice.
///
/// The memo lives only as long as the kernel: a decision depends on the
/// viewer, the clock and the rows read, so a longer-lived one would serve
/// stale answers. Construct a fresh kernel per request; never store one in
/// `AppState` or anywhere longer-lived than a request. Only the plugins'
/// part of a decision outlives a request, in [`PluginAnswers`], filed
/// under everything the host knows it depends on.
pub struct VisibilityKernel<'a> {
    state: &'a AppState,
    subject: Subject,
    memo: tokio::sync::Mutex<HashMap<(Action, Resource), Decision>>,
    /// Submission rows the caller already read; see [`Self::know_submission`].
    known_submissions: std::sync::Mutex<HashMap<i32, crate::entity::submission::Model>>,
    /// Contest rows the caller already read; see [`Self::know_contest`].
    known_contests: std::sync::Mutex<HashMap<i32, crate::entity::contest::Model>>,
    /// Whether the subject is registered in each contest a decision so far
    /// resolved; see [`Self::participates`].
    participation: std::sync::Mutex<HashMap<i32, bool>>,
}

impl<'a> VisibilityKernel<'a> {
    /// One kernel per request, for exactly one subject. The memo lives
    /// exactly as long as this value.
    pub fn new(state: &'a AppState, subject: Subject) -> Self {
        Self {
            state,
            subject,
            memo: tokio::sync::Mutex::new(HashMap::new()),
            known_submissions: std::sync::Mutex::new(HashMap::new()),
            known_contests: std::sync::Mutex::new(HashMap::new()),
            participation: std::sync::Mutex::new(HashMap::new()),
        }
    }

    /// Hand the kernel an active contest row this request already read, so
    /// deciding on anything in that contest does not read it again.
    pub fn know_contest(&self, contest: crate::entity::contest::Model) {
        self.known_contests
            .lock()
            .expect("known contests lock")
            .insert(contest.id, contest);
    }

    /// Whether the subject is registered in `contest_id`, when a decision of
    /// this kernel already looked it up (`None` otherwise, and always for an
    /// anonymous subject).
    pub fn participates(&self, contest_id: i32) -> Option<bool> {
        self.participation
            .lock()
            .expect("participation lock")
            .get(&contest_id)
            .copied()
    }

    /// Hand the kernel a submission row this request already read, so
    /// deciding on `Resource::Submission(sub.id)` does not read it again.
    pub fn know_submission(&self, sub: crate::entity::submission::Model) {
        self.known_submissions
            .lock()
            .expect("known submissions lock")
            .insert(sub.id, sub);
    }

    /// Single-resource convenience wrapper over [`Self::decide_batch`].
    pub async fn decide(&self, action: Action, resource: Resource) -> Result<Decision, AppError> {
        Ok(self.decide_batch(action, &[resource]).await?.remove(0))
    }

    /// Refuses work for problem `problem_id` of `contest` (a submission or a
    /// code run) that this subject may not submit to it, as the 404 a problem
    /// outside the contest gets, naming no reason. Every path that runs a
    /// contestant's code against a contest's problem asks this before its own
    /// checks of the contest's time.
    pub async fn require_contest_submit(
        &self,
        contest: &crate::entity::contest::Model,
        problem_id: i32,
    ) -> Result<(), AppError> {
        let decision = self
            .decide(
                Action::Submit,
                Resource::Problem {
                    contest_id: Some(contest.id),
                    problem_id,
                },
            )
            .await;
        // A plugin the decision needs is disabled: for new work that is the
        // contest type being closed, and it is not an answer to retry.
        if let Err(AppError::PluginDisabled(plugin_id)) = &decision
            && let Some(contest_type) = contest.contest_type.as_deref()
        {
            return Err(AppError::ContestTypeDisabled {
                contest_type: contest_type.to_string(),
                plugin_id: plugin_id.clone(),
            });
        }
        if decision?.is_denied() {
            return Err(AppError::NotFound(
                "Problem not found in this contest".into(),
            ));
        }
        Ok(())
    }

    /// Whether a visibility plugin may narrow what the host rules allow this
    /// subject on resources of `kind` under `scope`: the contest type every row of a
    /// list query falls under, or [`ResourceScope::Unknown`] for a list that
    /// spans contests. When it may not, a list query that encodes the host
    /// rules in SQL counts exactly the rows the caller is shown; when it may,
    /// such a count would disclose rows the plugin hides. And when it may
    /// not, every subject the host rules show a row alike is shown it alike.
    pub fn plugins_may_narrow(
        &self,
        scope: &ResourceScope,
        kind: plugin_core::manifest::VisibilityKind,
    ) -> bool {
        self.subject.narrowed_by_plugins()
            && plugin_query::plugins_may_narrow(self.state, scope, kind)
    }

    /// Whether visibility plugins narrow what this kernel's subject sees
    /// (see `Subject::narrowed_by_plugins`). A subject they do not narrow
    /// sees every outcome, withheld feedback included.
    pub fn narrowed_by_plugins(&self) -> bool {
        self.subject.narrowed_by_plugins()
    }

    /// Batched, memoized, per-viewer reachability decision, for this
    /// kernel's fixed `Subject` (see the struct docs for why `Subject` is
    /// not a parameter here).
    ///
    /// 1. Dedupe `resources`, preserving first-seen order.
    /// 2. Drop any entry the memo already has an answer for.
    /// 3. `host_decide` the remaining misses in one batch (`admin_override`
    ///    short-circuits *inside* `host_decide` to all-`Allow`, with zero
    ///    queries). This also
    ///    resolves `submission_contest_ids`, `host_decide`'s out-param
    ///    mapping every `Resource::Submission` miss to its own
    ///    `contest_id` - needed by step 4 so each resource can be stamped
    ///    with its OWN authoritative contest scope (see
    ///    `resource_contest_id`) instead of a lossy batch-level guess.
    /// 4. Unless plugins do not narrow the subject
    ///    (`Subject::narrowed_by_plugins`) - in which case they are never
    ///    consulted at all, full stop - send only the misses the
    ///    host did NOT already `Deny` to `query_plugins`, in their original
    ///    relative order, each carrying its own `contest_id` via
    ///    `resource_contest_id`. A host `Deny` is final (`meet(Deny, _)
    ///    == Deny`), so a resource the host denied never crosses into
    ///    plugin code.
    /// 5. `meet` each host decision with its corresponding plugin decision,
    ///    written back at that resource's own index in the miss list - never
    ///    appended positionally, since the plugin's answer slice is shorter
    ///    than the miss list whenever any resource was host-denied.
    /// 6. Store every miss's final decision in the memo.
    /// 7. Re-expand: look every entry of the caller's ORIGINAL `resources`
    ///    slice up in the memo, in order, including duplicates.
    pub async fn decide_batch(
        &self,
        action: Action,
        resources: &[Resource],
    ) -> Result<Vec<Decision>, AppError> {
        if resources.is_empty() {
            return Ok(Vec::new());
        }

        // Step 1: dedupe, preserving first-seen order.
        let mut unique: Vec<Resource> = Vec::new();
        let mut seen: HashSet<Resource> = HashSet::new();
        for r in resources {
            if seen.insert(r.clone()) {
                unique.push(r.clone());
            }
        }

        // Step 2: consult the memo. Locked only long enough to read it - the
        // lock is dropped before the `host_decide`/`query_plugins` awaits
        // below, so a concurrent `decide`/`decide_batch` call on this same
        // kernel is never blocked behind a slow DB or plugin round trip
        // (see the struct docs for what that concurrency can and cannot
        // cause).
        let mut misses: Vec<Resource> = Vec::new();
        {
            let memo = self.memo.lock().await;
            for r in &unique {
                if !memo.contains_key(&(action, r.clone())) {
                    misses.push(r.clone());
                }
            }
        }

        if !misses.is_empty() {
            let mut scopes = HostScopes {
                resolve_contests: self.subject.narrowed_by_plugins()
                    && plugin_query::scoped_querier_loaded(self.state),
                known_submissions: self
                    .known_submissions
                    .lock()
                    .expect("known submissions lock")
                    .clone(),
                known_contests: self
                    .known_contests
                    .lock()
                    .expect("known contests lock")
                    .clone(),
                ..HostScopes::default()
            };
            let host_decisions = host_decide(
                &self.state.db,
                self.state.clock.now(),
                &self.subject,
                action,
                &misses,
                &mut scopes,
            )
            .await?;
            self.participation
                .lock()
                .expect("participation lock")
                .extend(scopes.participation.iter().map(|(k, v)| (*k, *v)));
            // Compiled out in release, and that is safe — `host_decide`
            // (`host_rules.rs`) builds its return value as
            // `resources.iter().map(...).collect()`, a `.map()` over its own
            // `resources` parameter (here, `misses`), which is
            // length-preserving by construction, unconditionally, in any
            // build profile. This assertion exists only to fail loudly, in
            // tests, if a future edit to `host_decide` ever replaces that
            // `.map()` with something that no longer preserves length.
            debug_assert_eq!(
                host_decisions.len(),
                misses.len(),
                "host_decide must answer one Decision per resource, positionally"
            );

            let final_decisions = if !self.subject.narrowed_by_plugins() {
                // Decision #1: plugins never narrow admin_override or staff
                // (`Subject::narrowed_by_plugins`). The host decision is
                // final and query_plugins is never called, for any resource
                // in this batch.
                host_decisions
            } else {
                // Decision #2: never pay a WASM crossing to confirm a host
                // Deny. Only resources the host did NOT deny go to
                // query_plugins, and `plugin_target_indices[i]` records
                // exactly which index in `misses`/`host_decisions` the i-th
                // plugin answer belongs back at - getting this misaligned
                // is the most dangerous bug available here, since it would
                // hand one resource's decision to another.
                let mut plugin_targets: Vec<Resource> = Vec::new();
                let mut plugin_target_indices: Vec<usize> = Vec::new();
                for (i, d) in host_decisions.iter().enumerate() {
                    if !d.is_denied() {
                        plugin_targets.push(misses[i].clone());
                        plugin_target_indices.push(i);
                    }
                }

                let mut final_decisions = host_decisions;
                if !plugin_targets.is_empty() {
                    // Stamp each resource's OWN authoritative contest_id,
                    // built in lockstep with `plugin_targets` so
                    // it stays positional with it - `contest_scope` below is
                    // only ever the batch-level hint, never a substitute for
                    // this.
                    let target_contests: Vec<ResourceContest> = plugin_targets
                        .iter()
                        .map(|r| {
                            let id = resource_contest_id(r, &scopes);
                            ResourceContest {
                                id,
                                phase: id.and_then(|c| scopes.contest_phases.get(&c).copied()),
                                state: resource_state(r, id, &scopes),
                            }
                        })
                        .collect();
                    // Each resource's contest type routes it to the queriers
                    // that govern it.
                    let target_scopes: Vec<ResourceScope> = target_contests
                        .iter()
                        .map(|c| match c.id.and_then(|c| scopes.contest_types.get(&c)) {
                            Some(contest_type) => ResourceScope::ContestType(contest_type.clone()),
                            None => ResourceScope::Unknown,
                        })
                        .collect();
                    let contest_id = contest_scope(&plugin_targets);
                    let plugin_decisions = query_plugins(
                        self.state,
                        &self.subject,
                        action,
                        contest_id,
                        &plugin_targets,
                        &target_contests,
                        &target_scopes,
                    )
                    .await?;
                    // Compiled out in release, and that is safe —
                    // `query_plugins` (`plugin_query.rs`) always returns
                    // exactly `resources.len()` decisions: the empty-batch,
                    // poisoned-registry, and zero-queriers early returns are
                    // each an explicit `vec![_; resources.len()]`, and the
                    // fold loop's `combined` is seeded at that same length
                    // and then only ever passed through `meet_positionally`,
                    // whose own doc comment establishes it preserves length
                    // given same-length inputs — all real (non-debug)
                    // guarantees. This assertion exists only to fail loudly,
                    // in tests, if a future edit to `query_plugins` ever
                    // breaks that chain.
                    debug_assert_eq!(
                        plugin_decisions.len(),
                        plugin_targets.len(),
                        "query_plugins must answer one Decision per resource it was sent, positionally"
                    );

                    for (target_pos, &miss_index) in plugin_target_indices.iter().enumerate() {
                        final_decisions[miss_index] = final_decisions[miss_index]
                            .clone()
                            .meet(plugin_decisions[target_pos].clone());
                    }
                }
                final_decisions
            };

            // An action other than reading cannot be partly done: one a
            // plugin cannot decide right now is refused with the outage.
            if action != Action::Read
                && let Some(outage) = final_decisions.iter().find_map(Decision::outage)
            {
                return Err(outage.clone().into());
            }

            // Step 6: store. Re-locks (rather than holding the Step 2 guard
            // across the awaits above) for the same reason noted there.
            let mut memo = self.memo.lock().await;
            for (r, d) in misses.into_iter().zip(final_decisions) {
                memo.insert((action, r), d);
            }
        }

        // Step 7: re-expand to the caller's original positional order,
        // including duplicates. Every entry of `resources` is guaranteed to
        // be in the memo by this point - it was either already there, or was
        // just inserted above.
        let memo = self.memo.lock().await;
        Ok(resources
            .iter()
            .map(|r| {
                memo.get(&(action, r.clone()))
                    .cloned()
                    .expect("every resource was decided and memoized above before re-expansion")
            })
            .collect())
    }

    /// Decide, then wrap. The only public way to obtain a `Visible<T>`.
    /// Returns `Ok(None)` when the decision is `Deny`, so callers filter a
    /// list by dropping `None` and render a detail 404 on `None` - a denied
    /// resource is never rendered as a placeholder, because a placeholder
    /// confirms it exists.
    pub async fn fetch_visible<T: serde::Serialize + serde::de::DeserializeOwned + Governed>(
        &self,
        action: Action,
        resource: Resource,
        entity: T,
    ) -> Result<Option<Visible<T>>, AppError> {
        let decision = self.decide(action, resource.clone()).await?;
        let feedback = if decision.is_denied() {
            HashMap::new()
        } else {
            self.submission_feedback(std::slice::from_ref(&resource))
                .await?
        };
        Ok(wrap_visible(&resource, entity, decision, &feedback))
    }

    /// Batched form. Input and output are positionally aligned; denied
    /// entries come back as `None`.
    pub async fn fetch_visible_batch<
        T: serde::Serialize + serde::de::DeserializeOwned + Governed,
    >(
        &self,
        action: Action,
        items: Vec<(Resource, T)>,
    ) -> Result<Vec<Option<Visible<T>>>, AppError> {
        let resources: Vec<Resource> = items.iter().map(|(r, _)| r.clone()).collect();
        let decisions = self.decide_batch(action, &resources).await?;
        let allowed_resources: Vec<_> = resources
            .iter()
            .zip(&decisions)
            .filter(|(_, decision)| !decision.is_denied())
            .map(|(r, _)| r.clone())
            .collect();
        let feedback = self.submission_feedback(&allowed_resources).await?;
        Ok(items
            .into_iter()
            .zip(decisions)
            .map(|((resource, entity), d)| wrap_visible(&resource, entity, d, &feedback))
            .collect())
    }

    async fn submission_feedback(
        &self,
        resources: &[Resource],
    ) -> Result<HashMap<i32, crate::services::submission_feedback::Feedback>, AppError> {
        if !self.subject.narrowed_by_plugins() {
            return Ok(HashMap::new());
        }
        let ids: Vec<i32> = resources
            .iter()
            .filter_map(|r| match r {
                Resource::Submission(id) => Some(*id),
                _ => None,
            })
            .collect();
        crate::services::submission_feedback::load(self.state, &ids).await
    }
}

/// Wraps `entity` under `decision`, or `None` when denied. A mask that
/// blanks a value the response type requires ([`visible::admits`]) denies
/// too: the viewer is shown less than the plugin asked, never more, and every
/// answer parses as its API type.
///
/// A submission's status is the root of its outcome: every submission shape
/// carries one, and a verdict, score or result implies it. A decision that
/// hides a submission's status ([`SUBMISSION_STATUS_PATH`]) therefore
/// withholds its whole outcome: the submission is presented exactly as one
/// whose feedback is withheld (`Withheld::Hidden`), instead of carrying a
/// `null` status with no reason.
///
/// [`SUBMISSION_STATUS_PATH`]: broccoli_server_sdk::visibility::SUBMISSION_STATUS_PATH
fn wrap_visible<T: serde::Serialize + serde::de::DeserializeOwned + Governed>(
    resource: &Resource,
    entity: T,
    decision: Decision,
    feedback: &HashMap<i32, crate::services::submission_feedback::Feedback>,
) -> Option<Visible<T>> {
    use crate::services::submission_feedback::Feedback;
    use broccoli_server_sdk::visibility::SUBMISSION_STATUS_PATH;
    if let Decision::Redact(mask) | Decision::Withheld { mask, .. } = &decision
        && !visible::admits(&entity, mask)
    {
        tracing::warn!(
            ?resource,
            ?mask,
            shape = std::any::type_name::<T>(),
            "A visibility mask blanks a value its response cannot leave out; the resource is withheld"
        );
        return None;
    }
    let presented = match (resource, &decision) {
        (_, Decision::Deny) => return None,
        (Resource::Submission(_), Decision::Redact(mask))
            if mask.covers(SUBMISSION_STATUS_PATH) =>
        {
            Some(Feedback::Withheld)
        }
        (Resource::Submission(id), _) => feedback.get(id).cloned(),
        (_, _) => None,
    };
    Some(Visible::new(entity, decision).with_feedback(presented))
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)] // Fixtures are stamped with real time.
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex as StdMutex, RwLock};

    use broccoli_server_sdk::types::{VisibilityQueryInput, VisibilityQueryOutput, WireDecision};
    use common::SubmissionStatus;
    use common::db::DatabaseConnection;
    use common::storage::filesystem::FilesystemBlobStore;
    use plugin_core::config::PluginConfig;
    use plugin_core::manifest::{
        PluginManifest, ServerConfig as ManifestServerConfig, ServerQuery,
    };
    use plugin_core::registry::{PluginEntry, PluginRegistry, PluginStatus};
    use plugin_core::traits::PluginManager;
    use sea_orm::{DatabaseBackend, MockDatabase};

    use super::*;
    use crate::config::{
        AppConfig, AuthConfig, BlobStoreConfig, BootstrapConfig, CorsConfig, DatabaseConfig,
        MqAppConfig, ServerConfig, SubmissionConfig,
    };
    use crate::dispatcher::permits::DispatcherSemaphore;
    use crate::entity::contest_user;
    use crate::extractors::auth::AuthUser;
    use crate::registry::{
        CheckerStageRegistry, ContestTypeRegistry, EvaluateBatches, EvaluatorRegistry,
        LanguageResolverRegistry, OperationBatches, OperationWaiters,
    };
    use crate::state::RegistryState;
    use crate::test_support::MockPlugins;

    // -----------------------------------------------------------------
    // Fixtures shared by every test below.
    // -----------------------------------------------------------------

    fn subject(user_id: i32) -> Subject {
        Subject::from_auth_user(&AuthUser {
            user_id,
            session_id: 0,
            username: "viewer".into(),
            roles: vec![],
            permissions: vec![],
        })
    }

    /// `hours` is an offset from now: negative = past, positive = future.
    /// Mirrors `host_rules::tests::contest_row` (duplicated locally - that
    /// helper is private to `host_rules`'s own test module).
    fn contest_row(
        id: i32,
        is_public: bool,
        activate_hours: Option<i64>,
        deactivate_hours: Option<i64>,
        submissions_visible: bool,
    ) -> crate::entity::contest::Model {
        let now = chrono::Utc::now();
        crate::entity::contest::Model {
            id,
            title: "Contest".into(),
            description: "desc".into(),
            activate_time: activate_hours.map(|h| now + chrono::Duration::hours(h)),
            deactivate_time: deactivate_hours.map(|h| now + chrono::Duration::hours(h)),
            start_time: now - chrono::Duration::hours(2),
            end_time: now + chrono::Duration::hours(2),
            is_public,
            submissions_visible,
            show_compile_output: true,
            show_participants_list: true,
            public_results: false,
            contest_type: None,
            pauses: Default::default(),
            latest_lag_ms: 0,
            latest_overtime_ms: 0,
            held_since_ms: None,
            created_at: now,
            updated_at: now,
            deleted_at: None,
        }
    }

    /// Mirrors `host_rules::tests::submission_row` (private to that
    /// module's own test module).
    fn submission_row(
        id: i32,
        user_id: i32,
        contest_id: Option<i32>,
    ) -> crate::entity::submission::Model {
        let now = chrono::Utc::now();
        crate::entity::submission::Model {
            id,
            files: serde_json::json!({}),
            language: "cpp".into(),
            user_id,
            problem_id: 1,
            contest_id,
            contest_type: "beta".into(),
            attempt_id: None,
            status: SubmissionStatus::Pending,
            verdict: None,
            compile_output: None,
            error_code: None,
            error_message: None,
            score: None,
            time_used: None,
            memory_used: None,
            judge_epoch: 0,
            max_judge_epoch: 0,
            target_worker_id: None,
            system_error_retries: 0,
            created_at: now,
            judged_at: None,
            client_addr: None,
            session_id: None,
        }
    }

    /// A `Loaded` plugin entry that registers one `visibility` query.
    /// Mirrors `plugin_query::tests::visibility_plugin_entry` (private to
    /// that module).
    fn visibility_plugin_entry(plugin_id: &str) -> PluginEntry {
        let manifest = PluginManifest {
            name: plugin_id.to_string(),
            version: "0.1.0".to_string(),
            description: None,
            server: Some(ManifestServerConfig {
                entry: "entry.wasm".to_string(),
                permissions: vec![],
                routes: vec![],
                hooks: vec![],
                queries: vec![ServerQuery {
                    topic: "visibility".to_string(),
                    function: "decide_visibility".to_string(),
                    outside_contest: vec![],
                    decides: vec![],
                }],
                timers: vec![],
                sql: Default::default(),
                default_checker_format: None,
                practice_contest_types: Vec::new(),
                archive: None,
                feeds: Vec::new(),
            }),
            web: None,
            translations: HashMap::new(),
            language_pack: None,
            config: HashMap::new(),
            package_formats: Default::default(),
        };
        let mut entry = PluginEntry::new(
            plugin_id.to_string(),
            PathBuf::from("/tmp/does-not-need-to-exist"),
            manifest,
        )
        .expect("manifest with no routes builds a valid entry");
        entry.status = PluginStatus::Loaded;
        entry
    }

    fn registry_with_visibility_plugin(plugin_id: &str) -> PluginRegistry {
        let entry = visibility_plugin_entry(plugin_id);
        let mut map = HashMap::new();
        map.insert(entry.id.clone(), entry);
        Arc::new(RwLock::new(map))
    }

    /// Answers each call by looking the resource up in `answers` (default
    /// `Allow` for anything not listed), and records how many times it was
    /// called and the full parsed input of each call - the latter lets
    /// tests assert on exactly what was sent to the plugin (which resources,
    /// with which `contest_id`, and the batch-level `QueryContext`).
    fn recording(
        registry: PluginRegistry,
        calls: Arc<AtomicUsize>,
        captured: Arc<StdMutex<Vec<VisibilityQueryInput>>>,
        answers: HashMap<(String, String), WireDecision>,
    ) -> MockPlugins {
        MockPlugins::new(registry, move |_, _, input| {
            calls.fetch_add(1, Ordering::SeqCst);
            let parsed: VisibilityQueryInput = serde_json::from_slice(input)
                .expect("test double: input must deserialize as VisibilityQueryInput");
            let decisions = parsed
                .resources
                .iter()
                .map(|r| {
                    answers
                        .get(&(r.kind.clone(), r.id.clone()))
                        .cloned()
                        .unwrap_or(WireDecision::Allow {})
                })
                .collect();
            captured.lock().unwrap().push(parsed);
            Ok(serde_json::to_vec(&VisibilityQueryOutput { decisions })
                .expect("serialize VisibilityQueryOutput"))
        })
    }

    /// Mirrors `plugin_query::tests::test_app_state` (private to that
    /// module), parameterized on `db` since these tests - unlike
    /// `plugin_query`'s - actually drive `host_decide` through it.
    async fn test_app_state(
        plugins: Arc<dyn PluginManager>,
        db: sea_orm::DatabaseConnection,
    ) -> AppState {
        let db = DatabaseConnection::from(db);
        let blob_dir = tempfile::tempdir().expect("create blob tempdir");
        let blob_store = Arc::new(
            FilesystemBlobStore::new(blob_dir.path().join("blobs"), 1024 * 1024)
                .await
                .expect("create blob store"),
        );
        let (metrics, prometheus_registry) =
            common::observability::init_metrics("broccoli-visibility-kernel-test");

        let operation_batches = OperationBatches::default();
        let operation_waiters: OperationWaiters = Arc::new(dashmap::DashMap::new());
        let evaluate_batches = EvaluateBatches::default();
        let contest_type_registry: ContestTypeRegistry = Default::default();
        let evaluator_registry: EvaluatorRegistry = Default::default();
        let checker_stage_registry: CheckerStageRegistry = Default::default();
        let language_resolver_registry: LanguageResolverRegistry = Default::default();

        AppState::from(crate::state::AppStateInner {
            plugins,
            db: db.clone(),
            clock: crate::clock::PlatformClock::local_for_tests(),
            plugin_config_cache: Default::default(),
            visibility_answers: Default::default(),
            config: AppConfig {
                server: ServerConfig {
                    host: "127.0.0.1".to_string(),
                    port: 0,
                    cors: CorsConfig {
                        allow_origins: vec![],
                        max_age: 3600,
                    },
                    public_base_url: None,
                    frontend_dist: PathBuf::from("/srv/dist"),
                    downloads_dir: None,
                    trusted_proxies: vec![],
                    id: String::new(),
                    dispatcher_lease_steal_enabled: true,
                    dispatcher_semaphore_enabled: true,
                    dispatcher_concurrency: 1,
                    dispatcher_admission_queue_max: 0,
                    max_queued_submissions: Some(0),
                    lease_ttl_secs: 1,
                    lease_refresh_interval_secs: 10,
                    steal_scan_interval_secs: 15,
                    steal_batch_size: 8,
                    max_dispatch_retries: 5,
                    max_system_error_retries: 50,
                    cancel_primitive_enabled: false,
                    claim_fiber_enabled: false,
                    plugin_timer_tick_interval_secs: 1,
                    plugin_timer_batch: 64,
                    plugin_timer_max_attempts: 5,
                },
                database: DatabaseConfig {
                    url: "mock://visibility-kernel-test".to_string(),
                    ..Default::default()
                },
                auth: AuthConfig {
                    jwt_secret: "test-secret".to_string(),
                    login_failure_limit: 0,
                    login_failure_window_secs: 60,
                },
                plugin: PluginConfig::default(),
                submission: SubmissionConfig::default(),
                storage: BlobStoreConfig::default(),
                mq: MqAppConfig::default(),
                observability: common::config::ObservabilityConfig::default(),
                batch_max_age_secs: 600,
                bootstrap: BootstrapConfig::default(),
                unknown_keys: Vec::new(),
            },
            // Never reached: these tests make no queue calls.
            mq: mq::Mq::lazy("redis://127.0.0.1:1", "unused").expect("valid url"),
            redis_client: None,
            blob_store,
            registries: RegistryState {
                contest_type_registry,
                evaluator_registry,
                checker_stage_registry,
                language_resolver_registry,
                operation_batches,
                operation_waiters,
                evaluate_batches,
                hook_registry: crate::hooks::new_shared_registry(),
                judging_sessions: Default::default(),
                live_dispatches: Default::default(),
            },
            metrics,
            prometheus_registry,
            dispatcher_permits: DispatcherSemaphore::new(true, 1, 0),
            worker_slots: Default::default(),
            last_workers: Default::default(),
            shared_reads: Default::default(),
            hold_rules: Default::default(),
            clarification_reads: Default::default(),
            import_jobs: Default::default(),
            live: crate::services::live_events::LiveEvents::disabled(),
            plugin_lifecycle: Default::default(),
            plugin_sql: crate::plugin_db::PluginSqlPools::new(
                db.clone(),
                "postgres://unused/plugin-sql",
                1,
                std::time::Duration::from_secs(1),
                &crate::database::app_session(&Default::default()),
            ),
        })
    }

    // -----------------------------------------------------------------
    // Brief's tests
    // -----------------------------------------------------------------

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn plugin_allow_cannot_override_host_deny() {
        let _guard = crate::metrics_test_lock();

        // Out-of-window contest -> host Deny (rule 2), regardless of
        // `is_public`.
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![contest_row(7, true, Some(-3), Some(-1), true)]])
            .append_query_results([Vec::<contest_user::Model>::new()])
            .into_connection();

        // A registered visibility querier exists and WOULD answer Allow if
        // called - `MockPlugins::never_called` panics on any call, so this
        // test only passes if decide_batch never reaches for it for this resource.
        let plugins: Arc<dyn PluginManager> = Arc::new(MockPlugins::never_called(
            registry_with_visibility_plugin("vis-plugin"),
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let decisions = kernel
            .decide_batch(Action::Read, &[Resource::Contest(7)])
            .await
            .unwrap();

        assert_eq!(decisions, vec![Decision::Deny]);
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn memoizes_within_one_batch() {
        let _guard = crate::metrics_test_lock();

        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![contest_row(7, true, Some(-1), None, true)]])
            .append_query_results([Vec::<contest_user::Model>::new()])
            .into_connection();

        let calls = Arc::new(AtomicUsize::new(0));
        let captured = Arc::new(StdMutex::new(Vec::new()));
        let plugins: Arc<dyn PluginManager> = Arc::new(recording(
            registry_with_visibility_plugin("vis-plugin"),
            calls.clone(),
            captured.clone(),
            HashMap::new(),
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let decisions = kernel
            .decide_batch(Action::Read, &[Resource::Contest(7), Resource::Contest(7)])
            .await
            .unwrap();

        assert_eq!(decisions, vec![Decision::Allow, Decision::Allow]);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "the plugin must be called exactly once"
        );
        assert_eq!(
            captured.lock().unwrap()[0].resources.len(),
            1,
            "the one call must have been for the deduped resource, not twice"
        );
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn result_is_positional_and_same_length_as_input() {
        let _guard = crate::metrics_test_lock();

        // Contest 1: private, non-member -> host Deny. Contest 2 and 3:
        // public, in-window -> host Allow; the plugin then Redacts 3 only.
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![
                contest_row(1, false, Some(-1), None, true),
                contest_row(2, true, Some(-1), None, true),
                contest_row(3, true, Some(-1), None, true),
            ]])
            .append_query_results([Vec::<contest_user::Model>::new()])
            .into_connection();

        let mut answers = HashMap::new();
        answers.insert(
            ("contest".to_string(), "3".to_string()),
            WireDecision::Redact {
                fields: vec!["x".to_string()],
            },
        );
        let plugins: Arc<dyn PluginManager> = Arc::new(recording(
            registry_with_visibility_plugin("vis-plugin"),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(StdMutex::new(Vec::new())),
            answers,
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let resources = vec![
            Resource::Contest(1),
            Resource::Contest(2),
            Resource::Contest(1),
            Resource::Contest(3),
        ];
        let decisions = kernel.decide_batch(Action::Read, &resources).await.unwrap();

        assert_eq!(decisions.len(), resources.len());
        assert_eq!(
            decisions,
            vec![
                Decision::Deny,
                Decision::Allow,
                Decision::Deny,
                Decision::Redact(FieldMask::new(["x".to_string()])),
            ]
        );
    }

    // -----------------------------------------------------------------
    // Mixed batches
    // -----------------------------------------------------------------

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn mixed_batch_denied_and_allowed_resources_resolve_independently() {
        let _guard = crate::metrics_test_lock();

        // A host-denied resource is excluded from the plugin call entirely,
        // while a host-allowed one still reaches it and can be narrowed. The
        // three final outcomes are pairwise distinct (Deny / Redact /
        // Allow), so a positional swap between any two changes the result.
        //
        // Contest 1: private, non-member -> host Deny. Contest 2 and 3:
        // public, in-window -> host Allow; the plugin then redacts 2 and
        // allows 3.
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![
                contest_row(1, false, Some(-1), None, true),
                contest_row(2, true, Some(-1), None, true),
                contest_row(3, true, Some(-1), None, true),
            ]])
            .append_query_results([Vec::<contest_user::Model>::new()])
            .into_connection();

        let mut answers = HashMap::new();
        answers.insert(
            ("contest".to_string(), "2".to_string()),
            WireDecision::Redact {
                fields: vec!["score".to_string()],
            },
        );
        let calls = Arc::new(AtomicUsize::new(0));
        let captured = Arc::new(StdMutex::new(Vec::new()));
        let plugins: Arc<dyn PluginManager> = Arc::new(recording(
            registry_with_visibility_plugin("vis-plugin"),
            calls.clone(),
            captured.clone(),
            answers,
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let resources = vec![
            Resource::Contest(1),
            Resource::Contest(2),
            Resource::Contest(3),
        ];
        let decisions = kernel.decide_batch(Action::Read, &resources).await.unwrap();

        // Every position asserted independently.
        assert_eq!(decisions[0], Decision::Deny, "contest 1 is host-denied");
        assert_eq!(
            decisions[1],
            Decision::Redact(FieldMask::new(["score".to_string()])),
            "contest 2 is host-allowed but plugin-redacted"
        );
        assert_eq!(
            decisions[2],
            Decision::Allow,
            "contest 3 is allowed by both host and plugin"
        );

        // The host-denied resource never crossed into the plugin call.
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(captured.lock().unwrap()[0].resources.len(), 2);
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn duplicate_resource_positions_get_identical_decision_and_single_plugin_call() {
        let _guard = crate::metrics_test_lock();

        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![contest_row(5, true, Some(-1), None, true)]])
            .append_query_results([Vec::<contest_user::Model>::new()])
            .into_connection();

        let mut answers = HashMap::new();
        answers.insert(
            ("contest".to_string(), "5".to_string()),
            WireDecision::Redact {
                fields: vec!["score".to_string()],
            },
        );
        let calls = Arc::new(AtomicUsize::new(0));
        let plugins: Arc<dyn PluginManager> = Arc::new(recording(
            registry_with_visibility_plugin("vis-plugin"),
            calls.clone(),
            Arc::new(StdMutex::new(Vec::new())),
            answers,
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let decisions = kernel
            .decide_batch(Action::Read, &[Resource::Contest(5), Resource::Contest(5)])
            .await
            .unwrap();

        assert_eq!(decisions.len(), 2);
        assert_eq!(
            decisions[0], decisions[1],
            "both positions must carry the identical decision"
        );
        assert_eq!(
            decisions[0],
            Decision::Redact(FieldMask::new(["score".to_string()]))
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "the plugin must be called at most once"
        );
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn admin_override_allows_everything_without_reaching_plugins() {
        let _guard = crate::metrics_test_lock();

        // host_decide's admin_override path touches the database zero
        // times, so an empty MockDatabase is enough.
        let db = MockDatabase::new(DatabaseBackend::Postgres).into_connection();

        // A registered visibility querier exists - MockPlugins::never_called
        // proves decide_batch never reaches it for an admin_override
        // subject, for any resource in the batch.
        let plugins: Arc<dyn PluginManager> = Arc::new(MockPlugins::never_called(
            registry_with_visibility_plugin("vis-plugin"),
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, Subject::admin_override());

        let resources = vec![
            Resource::Contest(1),
            Resource::Submission(2),
            Resource::Problem {
                contest_id: Some(1),
                problem_id: 3,
            },
        ];
        let decisions = kernel.decide_batch(Action::Read, &resources).await.unwrap();

        assert_eq!(
            decisions,
            vec![Decision::Allow, Decision::Allow, Decision::Allow]
        );
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn empty_batch_returns_empty_without_touching_state() {
        let _guard = crate::metrics_test_lock();

        let db = MockDatabase::new(DatabaseBackend::Postgres).into_connection();
        let plugins: Arc<dyn PluginManager> = Arc::new(MockPlugins::never_called(
            registry_with_visibility_plugin("vis-plugin"),
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let decisions = kernel.decide_batch(Action::Read, &[]).await.unwrap();

        assert_eq!(decisions, Vec::<Decision>::new());
    }

    // -----------------------------------------------------------------
    // Per-resource contest_id
    // -----------------------------------------------------------------

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn submission_resources_each_carry_their_own_contest_id() {
        let _guard = crate::metrics_test_lock();

        // Both submissions are owned by the viewer, so host_decide's rule 6
        // owner bypass answers Allow for both without ever fetching a
        // contest - Query 0 (submissions) is the only query this batch
        // needs (see `host_decide`'s module docs' "Batching" section).
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![
                submission_row(10, 1, Some(7)),
                submission_row(11, 1, Some(7)),
            ]])
            .into_connection();

        let captured = Arc::new(StdMutex::new(Vec::new()));
        let plugins: Arc<dyn PluginManager> = Arc::new(recording(
            registry_with_visibility_plugin("vis-plugin"),
            Arc::new(AtomicUsize::new(0)),
            captured.clone(),
            HashMap::new(),
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let decisions = kernel
            .decide_batch(
                Action::Read,
                &[Resource::Submission(10), Resource::Submission(11)],
            )
            .await
            .unwrap();
        assert_eq!(decisions, vec![Decision::Allow, Decision::Allow]);

        let captured = captured.lock().unwrap();
        assert_eq!(captured.len(), 1);
        let sent = &captured[0].resources;
        assert_eq!(sent.len(), 2);
        for r in sent {
            assert_eq!(r.kind, "submission");
            assert_eq!(
                r.contest_id,
                Some(7),
                "a pure-Submission batch must not lose its known contest_id (resource id {})",
                r.id
            );
        }
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn submission_batch_spanning_two_contests_stamps_each_resource_independently() {
        let _guard = crate::metrics_test_lock();

        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![
                submission_row(10, 1, Some(7)),
                submission_row(20, 1, Some(8)),
            ]])
            .into_connection();

        let captured = Arc::new(StdMutex::new(Vec::new()));
        let plugins: Arc<dyn PluginManager> = Arc::new(recording(
            registry_with_visibility_plugin("vis-plugin"),
            Arc::new(AtomicUsize::new(0)),
            captured.clone(),
            HashMap::new(),
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        kernel
            .decide_batch(
                Action::Read,
                &[Resource::Submission(10), Resource::Submission(20)],
            )
            .await
            .unwrap();

        let captured = captured.lock().unwrap();
        let sent = &captured[0].resources;
        let contest_id_of = |id: i32| {
            sent.iter()
                .find(|r| r.id == id.to_string())
                .unwrap()
                .contest_id
        };
        assert_eq!(
            contest_id_of(10),
            Some(7),
            "submission 10 must carry its own contest, not submission 20's"
        );
        assert_eq!(
            contest_id_of(20),
            Some(8),
            "submission 20 must carry its own contest, not submission 10's"
        );

        // The batch-level hint cannot represent two contests at once - this
        // is exactly why per-resource `contest_id` is the authority, not
        // this value. Grouping by contest does not fix the loss; this
        // assertion documents that the ambiguous hint is expected to stay
        // `None` even though every individual resource above still carries
        // its own correct id.
        assert_eq!(
            captured[0].context.contest_id, None,
            "a two-contest batch has no single request-level scope to hint at"
        );
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn contest_less_submission_gets_no_contest_id_not_a_wrong_one() {
        let _guard = crate::metrics_test_lock();

        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![submission_row(30, 1, None)]])
            .into_connection();

        let captured = Arc::new(StdMutex::new(Vec::new()));
        let plugins: Arc<dyn PluginManager> = Arc::new(recording(
            registry_with_visibility_plugin("vis-plugin"),
            Arc::new(AtomicUsize::new(0)),
            captured.clone(),
            HashMap::new(),
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let decisions = kernel
            .decide_batch(Action::Read, &[Resource::Submission(30)])
            .await
            .unwrap();
        assert_eq!(decisions, vec![Decision::Allow]);

        let captured = captured.lock().unwrap();
        assert_eq!(
            captured[0].resources[0].contest_id, None,
            "a genuinely contest-less submission must stay None, not silently inherit \
             some other resource's contest"
        );
    }

    // -----------------------------------------------------------------
    // `fetch_visible` / `fetch_visible_batch`
    // -----------------------------------------------------------------

    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
    struct ScoredEntity {
        id: i32,
        score: Option<i32>,
    }

    impl Governed for ScoredEntity {
        const HOST_DECIDED: Option<&'static [&'static str]> = Some(&["id"]);
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn fetch_visible_batch_aligns_positions_across_allow_redact_and_deny() {
        let _guard = crate::metrics_test_lock();

        // Contest 1: private, non-member -> host Deny.
        // Contest 2: public, in-window -> host Allow; plugin redacts "score".
        // Contest 3: public, in-window -> host Allow; plugin allows too.
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![
                contest_row(1, false, Some(-1), None, true),
                contest_row(2, true, Some(-1), None, true),
                contest_row(3, true, Some(-1), None, true),
            ]])
            .append_query_results([Vec::<contest_user::Model>::new()])
            .into_connection();

        let mut answers = HashMap::new();
        answers.insert(
            ("contest".to_string(), "2".to_string()),
            WireDecision::Redact {
                fields: vec!["score".to_string()],
            },
        );
        let plugins: Arc<dyn PluginManager> = Arc::new(recording(
            registry_with_visibility_plugin("vis-plugin"),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(StdMutex::new(Vec::new())),
            answers,
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let items = vec![
            (
                Resource::Contest(1),
                ScoredEntity {
                    id: 1,
                    score: Some(10),
                },
            ),
            (
                Resource::Contest(2),
                ScoredEntity {
                    id: 2,
                    score: Some(20),
                },
            ),
            (
                Resource::Contest(3),
                ScoredEntity {
                    id: 3,
                    score: Some(30),
                },
            ),
        ];
        let mut results = kernel
            .fetch_visible_batch(Action::Read, items)
            .await
            .unwrap();
        assert_eq!(results.len(), 3, "output must be the same length as input");

        // Index 0: host-denied -> None, never a wrapped placeholder - a
        // placeholder would confirm the resource exists.
        assert!(
            results[0].is_none(),
            "a denied resource must come back as None, not Some(Visible) around a placeholder"
        );

        // Index 1: plugin-redacted -> Some, and the mask actually blanks the
        // field once serialized, while leaving the other field untouched.
        let redacted = results[1]
            .take()
            .expect("contest 2 was redacted, not denied");
        let json = redacted.into_masked_json().unwrap();
        assert!(
            json["score"].is_null(),
            "redacted field must be blanked in the final JSON"
        );
        assert_eq!(json["id"], 2, "non-masked fields must survive untouched");

        // Index 2: fully allowed -> Some, unmasked.
        let allowed = results[2].take().expect("contest 3 was allowed");
        let json = allowed.into_masked_json().unwrap();
        assert_eq!(json["score"], 30, "an allowed resource must not be masked");
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn fetch_visible_single_deny_returns_none_not_placeholder() {
        let _guard = crate::metrics_test_lock();

        // Out-of-window contest -> host Deny (rule 2).
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([vec![contest_row(7, true, Some(-3), Some(-1), true)]])
            .append_query_results([Vec::<contest_user::Model>::new()])
            .into_connection();

        let plugins: Arc<dyn PluginManager> = Arc::new(MockPlugins::never_called(
            registry_with_visibility_plugin("vis-plugin"),
        ));
        let state = test_app_state(plugins, db).await;
        let kernel = VisibilityKernel::new(&state, subject(1));

        let result = kernel
            .fetch_visible(
                Action::Read,
                Resource::Contest(7),
                ScoredEntity {
                    id: 7,
                    score: Some(1),
                },
            )
            .await
            .unwrap();

        assert!(
            result.is_none(),
            "a denied resource must be None so callers 404 instead of rendering a placeholder"
        );
    }

    async fn busy_kernel_state(contests: Vec<crate::entity::contest::Model>) -> AppState {
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([contests])
            .append_query_results([Vec::<contest_user::Model>::new()])
            .into_connection();
        let plugins: Arc<dyn PluginManager> = Arc::new(MockPlugins::unavailable(
            registry_with_visibility_plugin("vis-plugin"),
        ));
        test_app_state(plugins, db).await
    }

    /// A busy plugin withholds what it governs: the read is answered with
    /// the host-decided fields and the reason, neither hidden as "not found"
    /// nor shown unmasked.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn an_unavailable_plugin_withholds_a_submission_instead_of_hiding_it() {
        let _guard = crate::metrics_test_lock();
        // The owner reads their own submission: the host decides it without
        // a query, and its feedback query finds nothing withheld.
        let state = busy_kernel_state(Vec::new()).await;
        let kernel = VisibilityKernel::new(&state, subject(1));
        kernel.know_submission(submission_row(5, 1, Some(2)));
        let json = kernel
            .fetch_visible(
                Action::Read,
                Resource::Submission(5),
                ScoredEntity {
                    id: 5,
                    score: Some(9),
                },
            )
            .await
            .expect("answered")
            .expect("not denied")
            .into_masked_json()
            .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "id": 5,
                "score": null,
                "withheld": {"reason": "plugin_outage", "outage": {"state": "unavailable"}},
            })
        );
    }

    /// A contest is a host record: a busy plugin takes nothing from a list of
    /// them.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn an_unavailable_plugin_takes_nothing_from_a_contest_list() {
        let _guard = crate::metrics_test_lock();
        let state = busy_kernel_state(vec![
            contest_row(2, true, Some(-1), None, true),
            contest_row(3, true, Some(-1), None, true),
        ])
        .await;
        let kernel = VisibilityKernel::new(&state, subject(1));
        let result = kernel
            .decide_batch(Action::Read, &[Resource::Contest(2), Resource::Contest(3)])
            .await
            .expect("answered");
        assert_eq!(result, vec![Decision::Allow, Decision::Allow]);
    }
}

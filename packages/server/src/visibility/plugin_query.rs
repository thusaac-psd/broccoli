//! Batched plugin visibility query - the point where an UNTRUSTED plugin
//! response enters the host's access-control decision.
//!
//! A plugin that cannot decide - a querier that cannot answer right now
//! ([`PluginError::is_unavailable`]: past the request's deadline, the server
//! draining, the plugin between loads, no instance to run it), or a
//! visibility plugin that is not loaded here at all (see
//! [`visibility_queriers`]) - withholds exactly the resources it governs:
//! each becomes [`Decision::Withheld`] with the [`PluginOutage`] saying why,
//! and is shown with only what the host decides, narrowed further by the
//! querier's last answer to the same question when it has a recent one (see
//! [`super::PluginAnswers`]). That is the plugin missing,
//! never a decision, so it never turns into `Deny` (which would read as "not
//! found") nor into the unmasked data. Every other failure mode - a poisoned
//! plugin-registry lock, a plugin trap, non-JSON or unparseable output, a
//! `decisions` vector whose length doesn't match the resource batch (in
//! EITHER direction), or an unrecognized decision variant - is the plugin's
//! answer gone wrong and collapses to `Decision::Deny` for every resource in
//! the batch. This mirrors the host's established fail-closed hook stance,
//! already pinned by `plugin_core::hook`'s
//! `non_json_output_fails_closed_reject` and `empty_output_fails_closed_reject`
//! tests: a failed visibility query must become a 404 to the end user, never
//! a 500 (a 500 both leaks that plugin logic exists and takes the scoreboard
//! down mid-contest).
//!
//! The pure mapping ([`decisions_from_output`]) is kept separate from the
//! async plugin call so the failure modes are unit-testable without a
//! plugin host.
//!
//! Multiple plugins may register `[[server.queries]] topic = "visibility"`.
//! Each is queried independently with an identical [`VisibilityQueryInput`],
//! and the per-plugin decision vectors are combined element-wise with
//! [`Decision::meet`] - associative and commutative, so the
//! registry's `HashMap`-backed (i.e. unordered) iteration order cannot
//! affect the result.
//!
//! Called from `VisibilityKernel::decide_batch`, alongside
//! `host_rules::host_decide` - only for the resources the host did not
//! already `Deny`.

use crate::providers::Provided;
use broccoli_api_types::visibility::PluginOutage;
use broccoli_server_sdk::types::{
    QueryContext, QueryResource, QuerySubject, VisibilityQueryInput, VisibilityQueryOutput,
    WireDecision,
};
use plugin_core::error::PluginError;
use plugin_core::manifest::VisibilityKind;
use plugin_core::registry::PluginStatus;

use crate::error::AppError;
use crate::state::AppState;

use super::memo::{PluginAnswers, Recall};
use super::{Action, Decision, FieldMask, Resource, ResourceState, Subject};

/// One plugin that declared a `[[server.queries]]` entry with
/// `topic = "visibility"` in its manifest: which plugin, which function to
/// call, and what it governs.
struct VisibilityQuerier {
    plugin_id: String,
    function: String,
    scope: QuerierScope,
    /// The only kinds of resource it is asked about (`[[server.queries]]
    /// decides`); empty: every kind.
    decides: Vec<VisibilityKind>,
    /// Which code answers: the loaded version and where it was unpacked.
    code: String,
}

impl VisibilityQuerier {
    /// Whether it is asked about resources of `kind` under `scope`.
    fn asked(&self, scope: &ResourceScope, kind: VisibilityKind) -> bool {
        self.scope.governs(scope) && (self.decides.is_empty() || self.decides.contains(&kind))
    }
}

/// What a visibility querier is consulted about, from the contest types it
/// registered when it loaded ([`crate::plugin_lifecycle::Governs`]), the
/// same record that scopes a missing plugin ([`Blind`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum QuerierScope {
    /// It registered no contest type (or none was recorded): every resource.
    Everything,
    /// Resources in contests of these types, and resources whose contest
    /// type the kernel could not tell.
    ContestTypes(std::collections::BTreeSet<String>),
}

/// What the kernel resolved about the contest one resource sits in, and
/// the rows it read for the resource.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ResourceContest {
    /// The resource's authoritative contest (see `resource_contest_id` in
    /// the kernel), `None` outside any contest.
    pub id: Option<i32>,
    /// That contest's phase, when the batch read the contest.
    pub phase: Option<crate::utils::contest::ContestPhase>,
    /// The digest of the rows read for the resource; never sent to a plugin.
    pub state: ResourceState,
}

/// The contest type a resource, or a whole list query, falls under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceScope {
    /// In a contest of this type (`None`: a contest with no type).
    ContestType(Option<String>),
    /// Not known: outside a contest, a contest the batch did not fetch, or a
    /// list spanning contests. Every querier is consulted.
    Unknown,
}

impl QuerierScope {
    fn of(state: &AppState, plugin_id: &str) -> Self {
        match state.plugin_lifecycle.governs(plugin_id) {
            Some(g) if !g.provides.contest_types.is_empty() => {
                QuerierScope::ContestTypes(g.provides.contest_types.into_iter().collect())
            }
            _ => QuerierScope::Everything,
        }
    }

    fn governs(&self, scope: &ResourceScope) -> bool {
        match (self, scope) {
            (QuerierScope::Everything, _) | (_, ResourceScope::Unknown) => true,
            (QuerierScope::ContestTypes(types), ResourceScope::ContestType(t)) => {
                t.as_ref().is_some_and(|t| types.contains(t))
            }
        }
    }
}

/// What this replica cannot decide right now, and why: resources governed by
/// a visibility plugin that is not `Loaded` here.
#[derive(Debug, Default, PartialEq, Eq)]
struct Blind {
    /// Resources in contests of these types (the contest types the missing
    /// plugins registered when they last loaded anywhere).
    types: std::collections::BTreeMap<String, PluginOutage>,
    /// Of `types`, each with a kind of resource an enabled missing plugin
    /// declares deciding outside any contest (`Governs::outside_contest`),
    /// with that plugin's outage: a read of that kind outside their contests
    /// is withheld too, since a plugin that cannot answer (loaded nowhere,
    /// not here, loading) may hide it wherever it is read, and its failing
    /// never shows it. A kind it does not declare follows the host's rules
    /// alone, and a plugin an administrator disabled governs no more than
    /// what is read through its own contests.
    outside: std::collections::BTreeMap<(String, VisibilityKind), PluginOutage>,
    /// Every resource: a missing plugin's scope is unknown, or it governs
    /// more than its contest types (it registered none).
    everything: Option<PluginOutage>,
}

impl Blind {
    fn is_empty(&self) -> bool {
        self.types.is_empty() && self.everything.is_none()
    }

    fn add(
        &mut self,
        scope: Option<Vec<String>>,
        outage: PluginOutage,
        outside_contest: &[VisibilityKind],
    ) {
        let worst = |slot: &mut Option<PluginOutage>| {
            *slot = Some(match slot.take() {
                Some(current) => current.worst(outage.clone()),
                None => outage.clone(),
            });
        };
        match scope {
            None => worst(&mut self.everything),
            Some(types) => {
                for t in types {
                    if !matches!(outage, PluginOutage::Disabled { .. }) {
                        for &kind in outside_contest {
                            let key = (t.clone(), kind);
                            let mut slot = self.outside.remove(&key);
                            worst(&mut slot);
                            self.outside.extend(slot.map(|o| (key, o)));
                        }
                    }
                    let mut slot = self.types.remove(&t);
                    worst(&mut slot);
                    self.types.extend(slot.map(|o| (t, o)));
                }
            }
        }
    }

    /// Why this replica cannot decide resources under `scope`, if it cannot.
    fn covers(&self, scope: &ResourceScope) -> Option<PluginOutage> {
        let by_type = match scope {
            ResourceScope::ContestType(t) => t.as_ref().and_then(|t| self.types.get(t)).cloned(),
            ResourceScope::Unknown => self.types.values().cloned().reduce(PluginOutage::worst),
        };
        match (self.everything.clone(), by_type) {
            (Some(a), Some(b)) => Some(a.worst(b)),
            (a, b) => a.or(b),
        }
    }
}

/// Every currently-`Loaded` plugin that registered a `[[server.queries]]`
/// entry with `topic = "visibility"`, plus what this replica is [`Blind`] to.
///
/// A plugin that governs resources but is not `Loaded` here cannot narrow
/// what they show, so this replica cannot decide them; serving them anyway
/// would show what the plugin hides (a frozen scoreboard's verdicts, say).
/// Two cases:
///
/// - It is enabled in the fleet's desired state (it failed to load here,
///   its files are missing here, or this replica has not converged onto an
///   enable yet): every other replica enforces it. Blind to what it
///   governs, as recorded fleet-wide by the last replica that loaded it
///   ([`crate::plugin_lifecycle::Governs`]), or to everything when no
///   replica recorded contest types for it. Whether a plugin missing from
///   this replica's disk declares a visibility query comes from the same
///   record, since there is no manifest here to read.
/// - It is disabled (or reloading) but last loaded as the visibility
///   plugin of some contest types that no enabled plugin provides (the
///   types [`crate::plugin_lifecycle::PluginLifecycle::disabled_provider`]
///   keeps closed, the rule submissions and the claim follow too): their
///   contests still depend on it. Blind to those contest types only; a
///   disabled plugin that governed no closed contest type, or never loaded,
///   governs nothing.
///
/// Only the governed resources are blind: standalone problems and other
/// contest types stay readable, so one missing plugin cannot take every
/// request on a replica down. [`query_plugins`] answers a blind resource
/// with [`Decision::Withheld`], its outage from
/// [`crate::plugin_lifecycle::PluginLifecycle::outage`].
///
/// A contest type with no visibility plugin at all has zero queriers, which
/// is deliberately "no plugin has an opinion": `query_plugins` returns
/// `Decision::Allow` (`Allow` is the `meet` lattice's identity element).
///
/// Returns `Err(())` only if the registry's `RwLock` is poisoned; the caller
/// denies the whole batch, since the set of queriers cannot be established.
fn visibility_queriers(state: &AppState) -> Result<(Vec<VisibilityQuerier>, Blind), ()> {
    let registry = state.plugins.get_registry().read().map_err(|_| {
        tracing::error!("visibility plugin registry lock poisoned; denying batch");
    })?;

    let mut queriers = Vec::new();
    for entry in registry.values() {
        if entry.status != PluginStatus::Loaded {
            continue;
        }
        let Some(server) = &entry.manifest.server else {
            continue;
        };
        for query in &server.queries {
            if query.topic == "visibility" {
                queriers.push(VisibilityQuerier {
                    plugin_id: entry.id.clone(),
                    function: query.function.clone(),
                    scope: QuerierScope::of(state, &entry.id),
                    decides: query.decides.clone(),
                    code: format!("{}\0{}", entry.manifest.version, entry.root_dir.display()),
                });
            }
        }
    }

    let mut blind = Blind::default();
    for (id, enabled) in state.plugin_lifecycle.desired_plugins() {
        let entry = registry.get(&id);
        if entry.is_some_and(|e| e.status == PluginStatus::Loaded) {
            continue;
        }
        let recorded = state.plugin_lifecycle.governs(&id);
        let outside_contest = recorded
            .as_ref()
            .map(|g| g.outside_contest.clone())
            .unwrap_or_default();
        let scope = if enabled {
            let declares = match entry {
                Some(e) => crate::plugin_lifecycle::declares_visibility(&e.manifest),
                None => recorded.as_ref().is_some_and(|g| g.visibility),
            };
            match recorded {
                _ if !declares => continue,
                Some(g) if !g.provides.contest_types.is_empty() => Some(g.provides.contest_types),
                _ => None,
            }
        } else {
            // Only the types it keeps closed: a type another enabled plugin
            // provides is served, and that provider governs it now.
            let closed: Vec<String> = match recorded {
                Some(g) if g.visibility => g
                    .provides
                    .contest_types
                    .into_iter()
                    .filter(|t| {
                        state
                            .plugin_lifecycle
                            .disabled_provider(Provided::ContestType, t)
                            .is_some()
                    })
                    .collect(),
                _ => continue,
            };
            if closed.is_empty() {
                continue;
            }
            Some(closed)
        };
        tracing::warn!(
            plugin_id = %id,
            enabled,
            status = ?entry.map(|e| &e.status),
            scope = ?scope,
            "a visibility plugin is not Loaded on this replica; what it governs \
             is withheld until it loads"
        );
        blind.add(scope, state.plugin_lifecycle.outage(&id), &outside_contest);
    }
    Ok((queriers, blind))
}

/// Whether a visibility plugin can narrow decisions on resources of `kind`
/// under `scope` on this replica: a loaded querier is asked about them, or,
/// for a kind a missing plugin withholds ([`Resource::degrades_in_outage`]),
/// a plugin that governs `scope` is enabled but missing here. A poisoned
/// registry counts as narrowing, since it denies everything.
pub(super) fn plugins_may_narrow(
    state: &AppState,
    scope: &ResourceScope,
    kind: VisibilityKind,
) -> bool {
    visibility_queriers(state).map_or(true, |(queriers, blind)| {
        queriers.iter().any(|q| q.asked(scope, kind))
            || (super::subject::degrades_in_outage(kind) && blind.covers(scope).is_some())
    })
}

/// Whether a loaded visibility querier is scoped to contest types, so the
/// kernel needs each resource's contest type to route it.
pub(super) fn scoped_querier_loaded(state: &AppState) -> bool {
    let Ok(registry) = state.plugins.get_registry().read() else {
        return false;
    };
    registry.values().any(|entry| {
        entry.status == PluginStatus::Loaded
            && crate::plugin_lifecycle::declares_visibility(&entry.manifest)
            && QuerierScope::of(state, &entry.id) != QuerierScope::Everything
    })
}

/// Why each of `resources` cannot be decided on this replica, if it cannot
/// (positional with `resources`). Contests and clarifications are host
/// records ([`Resource::degrades_in_outage`]), so they are never blind. A
/// resource is otherwise blind when it is governed by a missing plugin,
/// judged from the core schema the host owns:
///
/// - with a contest (`resource_contests`): that contest's type;
/// - a problem, sample or attachment reached outside a contest, or a
///   submission outside a contest: the contests its problem belongs to, but
///   only for an enabled plugin that declares deciding that kind outside a
///   contest (`Blind::outside`), which fails closed wherever the resource is
///   read, loaded nowhere included: a plugin's failure never shows what it
///   hides. A kind it does not declare follows the host's rules, and a
///   plugin an administrator disabled governs only what is read through its
///   own contests. A practice
///   submission is judged under its problem's own
///   default contest type, so submitting outside a contest is never blind
///   to another contest's type;
/// - a plugin that governs everything: everything.
///
/// One small query per kind present, made only while a visibility plugin is
/// down on this replica.
async fn blind_outages(
    state: &AppState,
    blind: &Blind,
    action: Action,
    resources: &[Resource],
    resource_contests: &[ResourceContest],
) -> Result<Vec<Option<PluginOutage>>, AppError> {
    let mut outages: Vec<Option<PluginOutage>> = resources
        .iter()
        .map(|r| blind.everything.clone().filter(|_| r.degrades_in_outage()))
        .collect();
    if blind.types.is_empty() {
        return Ok(outages);
    }
    let all_types: Vec<String> = blind.types.keys().cloned().collect();
    let outside_types: Vec<String> = blind
        .outside
        .keys()
        .map(|(t, _)| t.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut contests = Vec::new();
    let mut problems = Vec::new();
    let mut submissions = Vec::new();
    for (resource, contest) in resources.iter().zip(resource_contests) {
        match (&contest.id, resource) {
            (_, r) if !r.degrades_in_outage() => {}
            (Some(c), _) => contests.push(*c),
            (None, Resource::Submission(id)) => submissions.push(*id),
            (None, _) if action == Action::Submit => {}
            (None, r) => problems.extend(r.wire_problem_id()),
        }
    }
    let typed = async |sql: &str,
                       ids: Vec<i32>,
                       types: &[String]|
           -> Result<std::collections::HashMap<i32, String>, sea_orm::DbErr> {
        if ids.is_empty() || types.is_empty() {
            return Ok(Default::default());
        }
        let rows = sea_orm::ConnectionTrait::query_all_raw(
            &state.db,
            sea_orm::Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                sql,
                [ids.into(), types.to_vec().into()],
            ),
        )
        .await?;
        rows.iter()
            .map(|r| {
                Ok((
                    r.try_get::<i32>("", "id")?,
                    r.try_get::<String>("", "contest_type")?,
                ))
            })
            .collect()
    };
    let contests = typed(
        "SELECT id, contest_type FROM contest WHERE id = ANY($1) AND contest_type = ANY($2)",
        contests,
        &all_types,
    )
    .await?;
    let problems = typed(
        "SELECT DISTINCT ON (cp.problem_id) cp.problem_id AS id, c.contest_type FROM contest_problem cp \
           JOIN contest c ON c.id = cp.contest_id \
          WHERE cp.problem_id = ANY($1) AND c.contest_type = ANY($2)",
        problems,
        &outside_types,
    )
    .await?;
    let submissions = typed(
        "SELECT DISTINCT ON (s.id) s.id, c.contest_type FROM submission s \
           JOIN contest_problem cp ON cp.problem_id = s.problem_id \
           JOIN contest c ON c.id = cp.contest_id \
          WHERE s.id = ANY($1) AND c.contest_type = ANY($2)",
        submissions,
        &outside_types,
    )
    .await?;
    for ((outage, resource), contest) in outages.iter_mut().zip(resources).zip(resource_contests) {
        if !resource.degrades_in_outage() {
            continue;
        }
        let by_type = match (&contest.id, resource) {
            (Some(c), _) => contests.get(c).and_then(|t| blind.types.get(t)),
            (None, Resource::Submission(id)) => submissions
                .get(id)
                .and_then(|t| blind.outside.get(&(t.clone(), VisibilityKind::Submission))),
            (None, r) => r
                .wire_problem_id()
                .and_then(|p| problems.get(&p))
                .and_then(|t| blind.outside.get(&(t.clone(), r.kind()))),
        };
        if let Some(by_type) = by_type {
            *outage = Some(match outage.take() {
                Some(current) => current.worst(by_type.clone()),
                None => by_type.clone(),
            });
        }
    }
    Ok(outages)
}

/// Maximum number of dot-separated segments in one mask path.
///
/// `apply_mask`'s `blank_segments` (`mask.rs`) recurses once per segment that
/// matches real structure (once per non-`*` segment, once per array element
/// for a `*` segment) — an unbounded, plugin-controlled path would let a
/// plugin drive unbounded recursion depth, and a Rust stack overflow is
/// SIGSEGV/abort, not a catchable panic, so the kernel's fail-closed design
/// cannot contain it once it crosses this boundary. The deepest legitimate
/// path in this system today is 4 segments
/// (`result.test_case_results.*.verdict`); 32 leaves generous headroom for
/// deeper DTO shapes a future task might introduce while still bounding
/// worst-case recursion depth to a small, fixed constant.
const MAX_MASK_PATH_SEGMENTS: usize = 32;

/// Maximum byte length of one mask path string.
///
/// Independent of the segment-count check above: a single pathologically
/// long segment containing no `.` would pass the segment check but not this
/// one. 256 bytes comfortably fits every real field/segment name in this
/// codebase (the longest is a few dozen bytes) with generous headroom, while
/// still bounding the string-processing and allocation work spent per path.
const MAX_MASK_PATH_BYTES: usize = 256;

/// Maximum number of field strings any one `Redact` decision may carry for a
/// single resource, enforced TWICE:
///
/// 1. Here, per plugin response, by [`validate_redact_fields`] inside
///    [`decisions_from_output`] - bounds one plugin's own
///    `Vec<String>` before it becomes a `FieldMask`.
/// 2. Again, per resource, on the FINAL decision `query_plugins` returns for
///    that resource, after folding every registered plugin's response
///    together with [`Decision::meet`]. `meet` unions two `Redact` masks
///    (`FieldMask::union`) without revalidating the result, so N plugins each
///    answering right at this cap can fold into one `Redact` carrying up to
///    `N * MAX_MASK_FIELDS` paths - silently past this constant's bound if
///    nothing rechecked the union. `query_plugins` does that recheck (see the
///    loop at the end of that function): the growth there is bounded by the
///    number of plugins that declare `topic = "visibility"`, a trusted,
///    deploy-time-fixed count, not a per-request or attacker-controlled
///    quantity, so this is a precision fix (keeping the constant's meaning
///    accurate for the value that actually ships in a response), not a DoS
///    mitigation.
///
/// Bounds total per-decision validation/allocation work independently of any
/// one path's shape. A legitimate `Redact` (a feedback level) masks a handful
/// of fields; 64 leaves generous headroom without
/// letting a plugin attach an unbounded `Vec<String>` to one decision.
const MAX_MASK_FIELDS: usize = 64;

/// Validate a plugin-supplied `Redact` field list at the trust boundary —
/// the exact point plugin-authored strings are about to become host data via
/// `FieldMask::new`/`apply_mask`. See `MAX_MASK_PATH_SEGMENTS` for why this
/// exists: it must run here, before `FieldMask` is built, not inside
/// `mask.rs`, which stays a pure, total function over already-validated
/// input and must not itself decide access-control failure modes.
///
/// Returns the reason for the first violation found, for logging; the caller
/// treats any violation identically (deny the whole batch), so the reason is
/// diagnostic only, not part of the control flow.
fn validate_redact_fields(fields: &[String]) -> Result<(), &'static str> {
    if fields.len() > MAX_MASK_FIELDS {
        return Err("too many fields in one Redact decision");
    }
    for field in fields {
        if field.len() > MAX_MASK_PATH_BYTES {
            return Err("mask path exceeds max byte length");
        }
        if field.split('.').count() > MAX_MASK_PATH_SEGMENTS {
            return Err("mask path exceeds max segment count");
        }
    }
    Ok(())
}

/// Map a plugin response to decisions. Every failure mode collapses to
/// all-`Deny` — matching the host's established fail-closed hook stance
/// (`plugin_core::hook` tests `non_json_output_fails_closed_reject` and
/// `empty_output_fails_closed_reject`). This includes a `Redact` decision
/// whose `fields` violate `validate_redact_fields` (oversized path, too many
/// segments, or too many fields) — a malformed field mask is a protocol
/// violation exactly like a wrong-length decision vector, not a partial
/// answer to salvage.
fn decisions_from_output(
    plugin_id: &str,
    output: Result<VisibilityQueryOutput, String>,
    expected_len: usize,
) -> Vec<Decision> {
    let deny_all = || vec![Decision::Deny; expected_len];

    let Ok(out) = output else { return deny_all() };
    if out.decisions.len() != expected_len {
        return deny_all();
    }

    for decision in &out.decisions {
        if let WireDecision::Redact { fields } = decision
            && let Err(reason) = validate_redact_fields(fields)
        {
            plugin_core::guest_log::about(
                plugin_id,
                "A visibility plugin answered a malformed Redact field mask; denying the batch",
                reason,
            );
            return deny_all();
        }
    }

    out.decisions
        .into_iter()
        .map(|d| match d {
            WireDecision::Allow {} => Decision::Allow,
            WireDecision::Deny {} => Decision::Deny,
            WireDecision::Redact { fields } => Decision::Redact(FieldMask::new(fields)),
        })
        .collect()
}

/// Combine two same-length per-resource decision vectors positionally with
/// [`Decision::meet`]. Split out so order-independence (required because
/// multiple plugins are folded together, and the registry they come from is
/// a `HashMap`) is unit-testable on its own, without needing a plugin host.
///
/// The `debug_assert_eq!` below compiles out in release, but that is
/// safe — it is not the mechanism keeping `acc`/`next` the same length. This
/// function has one call site (`query_plugins`'s fold loop), where `acc`
/// starts as `vec![Decision::Allow; resources.len()]` and `next` is always
/// `decisions_from_output(..., resources.len())`'s return value, which
/// enforces `out.decisions.len() == expected_len` with a plain, unconditional
/// `if` (see `decisions_from_output` above, `deny_all()` on mismatch) — a
/// real check that still runs in release. `zip` would otherwise silently
/// truncate to the shorter length on a mismatch rather than panic, which is
/// exactly the failure mode worth guarding against; the debug assertion
/// exists only to fail loudly, in tests, the moment either of those two
/// real guarantees is ever broken by a future edit — not to provide the
/// guarantee itself.
fn meet_positionally(acc: Vec<Decision>, next: Vec<Decision>) -> Vec<Decision> {
    debug_assert_eq!(acc.len(), next.len());
    acc.into_iter().zip(next).map(|(a, b)| a.meet(b)).collect()
}

/// Batched, per-plugin visibility query. See the module docs for the
/// fail-closed contract. Returns one [`Decision`] per entry of `resources`,
/// in the same order — `Decision::Allow` for every resource when no plugin
/// has registered `topic = "visibility"` (vacuously true: no plugin
/// restricts anything further), which also means no plugin is called at all
/// when the batch is empty or no queriers are registered.
///
/// `contest_id` becomes `QueryContext.contest_id` — the REQUEST's contest
/// scope when the caller's endpoint is itself contest-scoped, `None`
/// otherwise. It is a hint (e.g. useful to a plugin that wants to reject a
/// query outright for an unrecognized contest), never the authority on any
/// individual resource's contest — a batch can span several contests at
/// once, which this single value cannot represent. `resource_contests`
/// (positional with `resources`, same length - see the `debug_assert_eq!`
/// below) is the authority: each entry becomes that resource's own
/// `QueryResource.contest_id` on the wire, resolved by the caller
/// (`VisibilityKernel::decide_batch`) from the resource
/// itself (`Contest`/`Problem`/`Sample`) or from `host_decide`'s submission
/// -> contest_id map (`Submission`). Do not re-derive a batch-wide
/// `contest_id` from `resource_contests` here or anywhere downstream -
/// that is exactly the lossy inference this parameter exists to avoid.
///
/// `resource_scopes` (positional with `resources`) routes each resource to
/// the queriers that govern it: a querier scoped to contest types is sent
/// only the resources under those types (or of unknown type), and has no
/// say on the rest.
pub(crate) async fn query_plugins(
    state: &AppState,
    subject: &Subject,
    action: Action,
    contest_id: Option<i32>,
    resources: &[Resource],
    resource_contests: &[ResourceContest],
    resource_scopes: &[ResourceScope],
) -> Result<Vec<Decision>, AppError> {
    if resources.is_empty() {
        return Ok(Vec::new());
    }
    // Compiled out in release, and that is safe for the same reason as
    // `meet_positionally`'s — this has one call site
    // (`VisibilityKernel::decide_batch`, `mod.rs`), where `target_contests`
    // is built as `plugin_targets.iter().map(...).collect()`: a `.map()` over
    // `plugin_targets` itself is length-preserving by construction,
    // unconditionally, in any build profile — not something a debug
    // assertion is needed to enforce. This assertion fails loudly, in tests,
    // if that `.map()` is ever replaced with something that does not
    // preserve length.
    debug_assert_eq!(
        resources.len(),
        resource_contests.len(),
        "resource_contests must be positional with resources"
    );
    debug_assert_eq!(
        resources.len(),
        resource_scopes.len(),
        "resource_scopes must be positional with resources"
    );

    let (queriers, blind) = match visibility_queriers(state) {
        Ok(found) => found,
        Err(()) => return Ok(vec![Decision::Deny; resources.len()]),
    };
    let mut outages = if blind.is_empty() {
        vec![None; resources.len()]
    } else {
        blind_outages(state, &blind, action, resources, resource_contests).await?
    };

    if queriers.is_empty() {
        return Ok(withhold_outages(
            vec![Decision::Allow; resources.len()],
            outages,
        ));
    }

    let query_resources: Vec<QueryResource> = resources
        .iter()
        .zip(resource_contests.iter())
        .map(|(r, contest)| QueryResource {
            kind: r.wire_kind().to_string(),
            id: r.wire_id(),
            contest_id: contest.id,
            problem_id: r.wire_problem_id(),
            contest_phase: contest.phase,
        })
        .collect();

    // Answers are kept only where a configuration change is heard of.
    let generation = state.plugin_config_cache.generation();
    let mut combined = vec![Decision::Allow; resources.len()];
    for querier in &queriers {
        let governed: Vec<usize> = (0..resources.len())
            .filter(|&i| querier.asked(&resource_scopes[i], resources[i].kind()))
            .collect();
        if governed.is_empty() {
            continue;
        }
        let input = VisibilityQueryInput {
            subject: QuerySubject {
                user_id: subject.user_id,
                authenticated: subject.authenticated,
                permissions: subject.permissions.clone(),
            },
            action: action.as_wire().to_string(),
            context: QueryContext { contest_id },
            resources: governed
                .iter()
                .map(|&i| query_resources[i].clone())
                .collect(),
        };
        let query = match serde_json::to_vec(&input) {
            Ok(query) => query,
            Err(e) => {
                let decisions = decisions_from_output(
                    &querier.plugin_id,
                    Err(PluginError::from(e).to_string()),
                    governed.len(),
                );
                combined =
                    meet_positionally(combined, spread(&governed, decisions, resources.len()));
                continue;
            }
        };
        let now = std::time::Instant::now();
        let key = generation.map(|generation| {
            PluginAnswers::key(
                [&querier.plugin_id, &querier.function, &querier.code],
                generation,
                state.shared_reads.write_epoch(&querier.plugin_id),
                &query,
                governed.iter().map(|&i| resource_contests[i].state),
            )
        });
        let recalled = key.as_ref().map_or(Recall::Missing, |key| {
            state.visibility_answers.recall(key, now)
        });
        let decisions = match recalled {
            Recall::Fresh(decisions) => decisions,
            recalled => {
                let call_result = state
                    .plugins
                    .call_raw(
                        &querier.plugin_id,
                        &querier.function,
                        query,
                        crate::interactive_call(),
                    )
                    .await
                    .and_then(|bytes| Ok(serde_json::from_slice::<VisibilityQueryOutput>(&bytes)?));
                match call_result {
                    Ok(out) => {
                        let decisions =
                            decisions_from_output(&querier.plugin_id, Ok(out), governed.len());
                        if let Some(key) = key {
                            state
                                .visibility_answers
                                .remember(key, decisions.clone(), now);
                        }
                        decisions
                    }
                    Err(e) if e.is_unavailable() => {
                        // It cannot answer in time: what it governs is
                        // withheld, as for a plugin that is not loaded at all.
                        tracing::warn!(plugin_id = %querier.plugin_id, host_error = %e, "visibility querier unavailable");
                        for &i in &governed {
                            if resources[i].degrades_in_outage() {
                                let outage =
                                    outages[i].take().map_or(PluginOutage::Unavailable, |o| {
                                        o.worst(PluginOutage::Unavailable)
                                    });
                                outages[i] = Some(outage);
                            }
                        }
                        match recalled {
                            // Its last answer to the same question still
                            // narrows that, never widens it: met with the
                            // outage, a stale `Allow` shows no more than the
                            // outage does and a stale `Redact` keeps its
                            // mask. A freeze the plugin starts from its own
                            // clock may have turned an `Allow` into a
                            // `Redact` since. A stale `Deny` takes nothing
                            // from the outage: an outage is never a denial,
                            // which would read as "not found".
                            Recall::Stale(decisions, _) => decisions
                                .into_iter()
                                .map(|d| match d {
                                    Decision::Deny => Decision::Allow,
                                    d => d,
                                })
                                .collect(),
                            _ => continue,
                        }
                    }
                    Err(e) => {
                        plugin_core::guest_log::about(
                            &querier.plugin_id,
                            "A visibility query failed",
                            &format!("{}: {e}", querier.function),
                        );
                        decisions_from_output(
                            &querier.plugin_id,
                            Err(e.to_string()),
                            governed.len(),
                        )
                    }
                }
            }
        };
        combined = meet_positionally(combined, spread(&governed, decisions, resources.len()));
    }

    Ok(enforce_mask_cap_post_union(withhold_outages(
        combined, outages,
    )))
}

/// One querier's decisions on the resources it governs (`governed`, indices
/// into the batch), spread over a batch of `len`: `Allow` where it has no
/// say.
fn spread(governed: &[usize], decisions: Vec<Decision>, len: usize) -> Vec<Decision> {
    let mut full = vec![Decision::Allow; len];
    for (&i, decision) in governed.iter().zip(decisions) {
        full[i] = decision;
    }
    full
}

/// Meet each decision with the outage, if any, that keeps it from being
/// made: the resource is shown with only what the host decides.
fn withhold_outages(decisions: Vec<Decision>, outages: Vec<Option<PluginOutage>>) -> Vec<Decision> {
    decisions
        .into_iter()
        .zip(outages)
        .map(|(decision, outage)| match outage {
            Some(outage) => decision.meet(Decision::Withheld {
                outage,
                mask: FieldMask::default(),
            }),
            None => decision,
        })
        .collect()
}

/// Reapply `MAX_MASK_FIELDS` to every `Redact` decision AFTER folding all
/// plugins' responses together, since `Decision::meet` unions two `Redact`
/// masks without revalidating the result - see `MAX_MASK_FIELDS`'s doc
/// comment. Any decision whose unioned mask is still within the cap is
/// returned unchanged (the common case: zero or one visibility plugin
/// registered, or several agreeing on overlapping/small masks).
///
/// A decision that ends up over the cap is escalated to `Decision::Deny`,
/// never silently truncated: dropping paths to fit the cap would make the
/// response show MORE than the union of every plugin's `Redact` said should
/// be hidden - an under-redaction, exactly backwards for a fail-closed
/// system. `Deny` is strictly more restrictive than any `Redact`, so this
/// can only narrow what the caller sees, never widen it - consistent with
/// `decisions_from_output`'s existing "any malformed mask denies the whole
/// resource" stance, just applied post-union instead of pre-union.
fn enforce_mask_cap_post_union(decisions: Vec<Decision>) -> Vec<Decision> {
    decisions
        .into_iter()
        .map(|decision| match decision {
            Decision::Redact(mask) | Decision::Withheld { mask, .. }
                if mask.len() > MAX_MASK_FIELDS =>
            {
                tracing::error!(
                    field_count = mask.len(),
                    max = MAX_MASK_FIELDS,
                    "visibility decision's Redact mask exceeds MAX_MASK_FIELDS after \
                     combining multiple plugins' responses; denying this resource"
                );
                Decision::Deny
            }
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::MockPlugins;

    fn types(names: &[&str]) -> std::collections::BTreeSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    fn in_contest(t: Option<&str>) -> ResourceScope {
        ResourceScope::ContestType(t.map(str::to_string))
    }

    #[test]
    fn a_scoped_querier_governs_its_types_and_unknown_scopes_only() {
        let scoped = QuerierScope::ContestTypes(types(&["alpha"]));
        assert!(scoped.governs(&in_contest(Some("alpha"))));
        assert!(!scoped.governs(&in_contest(Some("beta"))));
        assert!(!scoped.governs(&in_contest(None)));
        assert!(scoped.governs(&ResourceScope::Unknown));
        for scope in [
            in_contest(Some("beta")),
            in_contest(None),
            ResourceScope::Unknown,
        ] {
            assert!(QuerierScope::Everything.governs(&scope));
        }
    }

    #[test]
    fn blind_covers_what_the_missing_plugins_govern_with_why() {
        let disabled = PluginOutage::Disabled {
            plugin_id: "alpha".into(),
        };
        let mut blind = Blind::default();
        assert!(blind.covers(&ResourceScope::Unknown).is_none());
        blind.add(Some(vec!["alpha".into()]), disabled.clone(), &[]);
        assert_eq!(
            blind.covers(&in_contest(Some("alpha"))),
            Some(disabled.clone())
        );
        assert_eq!(blind.covers(&in_contest(Some("beta"))), None);
        assert_eq!(
            blind.covers(&ResourceScope::Unknown),
            Some(disabled.clone())
        );
        blind.add(None, PluginOutage::Unavailable, &[]);
        assert_eq!(
            blind.covers(&in_contest(None)),
            Some(PluginOutage::Unavailable)
        );
        assert_eq!(blind.covers(&in_contest(Some("alpha"))), Some(disabled));
    }

    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::{Arc, RwLock};

    use common::storage::filesystem::FilesystemBlobStore;
    use plugin_core::config::PluginConfig;
    use plugin_core::error::PluginError;
    use plugin_core::manifest::{
        PluginManifest, ServerConfig as ManifestServerConfig, ServerQuery,
    };
    use plugin_core::registry::{PluginEntry, PluginRegistry};
    use plugin_core::traits::PluginManager;
    use sea_orm::{DatabaseBackend, MockDatabase};

    use crate::config::{
        AppConfig, AuthConfig, BlobStoreConfig, BootstrapConfig, CorsConfig, DatabaseConfig,
        MqAppConfig, ServerConfig, SubmissionConfig,
    };
    use crate::dispatcher::permits::DispatcherSemaphore;
    use crate::registry::{
        CheckerStageRegistry, ContestTypeRegistry, EvaluateBatches, EvaluatorRegistry,
        LanguageResolverRegistry, OperationBatches, OperationWaiters,
    };
    use crate::state::RegistryState;

    fn mask(fields: &[&str]) -> FieldMask {
        FieldMask::new(fields.iter().map(|s| s.to_string()))
    }

    // ---------------------------------------------------------------------
    // decisions_from_output - pure, no plugin host needed
    // ---------------------------------------------------------------------

    #[test]
    fn length_mismatch_denies_whole_batch() {
        let out = VisibilityQueryOutput {
            decisions: vec![WireDecision::Allow {}],
        };
        assert_eq!(
            decisions_from_output("test-plugin", Ok(out), 3),
            vec![Decision::Deny, Decision::Deny, Decision::Deny],
            "a short decision vector is a protocol violation, not a partial answer"
        );
    }

    #[test]
    fn decisions_longer_than_resources_denies_whole_batch() {
        // A plugin that answers for more
        // resources than were asked about is just as much a protocol
        // violation as answering for fewer, and must fail closed the same
        // way - never truncated and treated as a partial answer.
        let out = VisibilityQueryOutput {
            decisions: vec![
                WireDecision::Allow {},
                WireDecision::Allow {},
                WireDecision::Deny {},
            ],
        };
        assert_eq!(
            decisions_from_output("test-plugin", Ok(out), 2),
            vec![Decision::Deny, Decision::Deny],
            "a long decision vector is also a protocol violation, not a partial answer"
        );
    }

    #[test]
    fn plugin_error_denies_whole_batch() {
        assert_eq!(
            decisions_from_output("test-plugin", Err("trap".into()), 2),
            vec![Decision::Deny, Decision::Deny]
        );
    }

    #[test]
    fn well_formed_output_maps_positionally() {
        let out = VisibilityQueryOutput {
            decisions: vec![
                WireDecision::Allow {},
                WireDecision::Redact {
                    fields: vec!["result.verdict".into()],
                },
                WireDecision::Deny {},
            ],
        };
        assert_eq!(
            decisions_from_output("test-plugin", Ok(out), 3),
            vec![
                Decision::Allow,
                Decision::Redact(FieldMask::new(["result.verdict".to_string()])),
                Decision::Deny,
            ]
        );
    }

    // ---------------------------------------------------------------------
    // decisions_from_output - Redact field-mask validation at the trust
    // boundary. A plugin-controlled path drives `apply_mask`'s recursion
    // depth (`mask.rs`), so an oversized/over-segmented path or an
    // oversized field list must fail the whole batch closed here, before
    // `FieldMask::new` ever sees it - never applied partially, never a
    // panic, never a plain error.
    // ---------------------------------------------------------------------

    #[test]
    fn oversized_redact_path_denies_whole_batch() {
        // One byte over MAX_MASK_PATH_BYTES, well within MAX_MASK_PATH_SEGMENTS.
        let long_path = "a".repeat(MAX_MASK_PATH_BYTES + 1);
        let out = VisibilityQueryOutput {
            decisions: vec![WireDecision::Redact {
                fields: vec![long_path],
            }],
        };
        assert_eq!(
            decisions_from_output("test-plugin", Ok(out), 1),
            vec![Decision::Deny],
            "a mask path over the byte limit must deny the batch, not truncate or apply it"
        );
    }

    #[test]
    fn over_segmented_redact_path_denies_whole_batch() {
        // Every segment is one byte, well within MAX_MASK_PATH_BYTES, but
        // there are more of them than MAX_MASK_PATH_SEGMENTS allows.
        let deep_path = vec!["a"; MAX_MASK_PATH_SEGMENTS + 1].join(".");
        let out = VisibilityQueryOutput {
            decisions: vec![WireDecision::Redact {
                fields: vec![deep_path],
            }],
        };
        assert_eq!(
            decisions_from_output("test-plugin", Ok(out), 1),
            vec![Decision::Deny],
            "a mask path over the segment limit must deny the batch, not truncate or apply it"
        );
    }

    #[test]
    fn oversized_redact_field_list_denies_whole_batch() {
        let too_many_fields: Vec<String> = (0..=MAX_MASK_FIELDS).map(|i| format!("f{i}")).collect();
        let out = VisibilityQueryOutput {
            decisions: vec![WireDecision::Redact {
                fields: too_many_fields,
            }],
        };
        assert_eq!(
            decisions_from_output("test-plugin", Ok(out), 1),
            vec![Decision::Deny],
            "a Redact decision with too many fields must deny the batch, not apply a subset"
        );
    }

    #[test]
    fn oversized_redact_field_list_at_non_first_index_denies_whole_batch() {
        // The batch-size-1 sibling test above cannot tell a full scan of
        // `out.decisions` apart from a validator that only ever looks at
        // index 0 - a batch size of 1 has no non-first index. Use a batch
        // of 3 with the oversized Redact at the LAST position.
        let too_many_fields: Vec<String> = (0..=MAX_MASK_FIELDS).map(|i| format!("f{i}")).collect();
        let out = VisibilityQueryOutput {
            decisions: vec![
                WireDecision::Allow {},
                WireDecision::Allow {},
                WireDecision::Redact {
                    fields: too_many_fields,
                },
            ],
        };
        assert_eq!(
            decisions_from_output("test-plugin", Ok(out), 3),
            vec![Decision::Deny, Decision::Deny, Decision::Deny],
            "a Redact decision with too many fields anywhere in the batch - not just at \
             index 0 - must deny the whole batch"
        );
    }

    // ---------------------------------------------------------------------
    // meet_positionally - pure, no plugin host needed
    // ---------------------------------------------------------------------

    #[test]
    fn combining_two_plugin_outputs_is_order_independent() {
        // query_plugins folds one plugin's decisions into another's with
        // `meet`, and the registry it iterates is a HashMap (unordered) -
        // the fold MUST NOT depend on which plugin's output is folded first.
        let a = vec![
            Decision::Allow,
            Decision::Deny,
            Decision::Redact(mask(&["x"])),
        ];
        let b = vec![
            Decision::Redact(mask(&["y"])),
            Decision::Allow,
            Decision::Allow,
        ];

        let a_then_b = meet_positionally(a.clone(), b.clone());
        let b_then_a = meet_positionally(b, a);

        assert_eq!(a_then_b, b_then_a);
        assert_eq!(
            a_then_b,
            vec![
                // meet(Allow, Redact(y)) = Redact(y) - Allow contributes no
                // fields, it's the identity element.
                Decision::Redact(mask(&["y"])),
                // meet(Deny, Allow) = Deny.
                Decision::Deny,
                // meet(Redact(x), Allow) = Redact(x).
                Decision::Redact(mask(&["x"])),
            ]
        );
    }

    // ---------------------------------------------------------------------
    // query_plugins - needs an AppState, so a minimal one is built here.
    // Most of these tests use `MockPlugins::never_called`, which panics on
    // any call, so they also serve as a hard check that `query_plugins` does
    // not reach for the plugin host at all when it has no work to do.
    // ---------------------------------------------------------------------

    /// A `Loaded` plugin entry that registers one `visibility` query.
    fn visibility_plugin_entry(plugin_id: &str) -> PluginEntry {
        visibility_plugin_entry_deciding(plugin_id, vec![])
    }

    /// A `Loaded` plugin entry whose `visibility` query decides only
    /// `decides` (every kind when it is empty).
    fn visibility_plugin_entry_deciding(
        plugin_id: &str,
        decides: Vec<VisibilityKind>,
    ) -> PluginEntry {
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
                    decides,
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

    /// A `Loaded` plugin entry that registers a server, but no queries at
    /// all (e.g. it only uses `[[server.hooks]]`).
    fn no_query_plugin_entry(plugin_id: &str) -> PluginEntry {
        let manifest = PluginManifest {
            name: plugin_id.to_string(),
            version: "0.1.0".to_string(),
            description: None,
            server: Some(ManifestServerConfig {
                entry: "entry.wasm".to_string(),
                permissions: vec![],
                routes: vec![],
                hooks: vec![],
                queries: vec![],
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

    // ---------------------------------------------------------------------
    // query_plugins - the multi-querier fold loop, with calls that SUCCEED.
    //
    // `MockPlugins::never_called` proves plugins are never called when they
    // shouldn't be; it cannot exercise the loop that combines two or more
    // *successful* responses. `canned` answers each `plugin_id` with a
    // canned, pre-serialized response (or a trap), so these tests drive the real
    // `for querier in &queriers` loop in `query_plugins` and the real
    // `HashMap`-backed `PluginRegistry` scan in `visibility_queriers`, not a
    // hand-rolled call to `meet_positionally`.
    // ---------------------------------------------------------------------

    enum CannedResponse {
        Ok(Vec<u8>),
        Trap,
        Unavailable,
    }

    /// Answers each `plugin_id` with its canned response; a plugin with none
    /// configured panics (a test-setup bug, not a case to fail closed on).
    fn canned(registry: PluginRegistry, responses: HashMap<String, CannedResponse>) -> MockPlugins {
        MockPlugins::new(registry, move |plugin_id, func_name, _| {
            match responses.get(plugin_id) {
                Some(CannedResponse::Ok(bytes)) => Ok(bytes.clone()),
                Some(CannedResponse::Trap) => Err(PluginError::ExecutionFailed {
                    plugin_id: plugin_id.to_string(),
                    func_name: func_name.to_string(),
                    depth: 1,
                    message: "deliberate test trap".to_string(),
                }),
                Some(CannedResponse::Unavailable) => Err(PluginError::Unavailable {
                    plugin_id: plugin_id.to_string(),
                    func_name: func_name.to_string(),
                }),
                None => panic!(
                    "no canned response configured for plugin_id='{plugin_id}' - fix the test"
                ),
            }
        })
    }

    fn canned_output(decisions: Vec<WireDecision>) -> Vec<u8> {
        serde_json::to_vec(&VisibilityQueryOutput { decisions })
            .expect("serialize canned VisibilityQueryOutput")
    }

    /// Builds a fresh `PluginRegistry` by inserting one `visibility_plugin_entry`
    /// per id, in the given sequence. `PluginRegistry` is a `HashMap`, so this
    /// does NOT guarantee the resulting iteration order matches insertion
    /// order (`std`'s `HashMap` never promises that) - which is exactly why
    /// `query_plugins`'s fold must not depend on it. What this DOES guarantee
    /// is that the test drives a registry built independently of any other
    /// test's registry, with the ids inserted in the stated sequence, so a
    /// regression that made the registry/fold insertion-order-sensitive (e.g.
    /// swapping `HashMap` for an order-preserving map plus a `break` after
    /// the first querier) would have a registry here to be sensitive to.
    fn registry_with_order(plugin_ids: &[&str]) -> PluginRegistry {
        let mut map = HashMap::new();
        for id in plugin_ids {
            let entry = visibility_plugin_entry(id);
            map.insert(entry.id.clone(), entry);
        }
        Arc::new(RwLock::new(map))
    }

    /// Mirrors `dispatcher::steal::tests`'s AppState literal (the sole
    /// existing precedent for this in the crate) so field drift between the
    /// two is easy to spot in review.
    async fn test_app_state(plugins: Arc<dyn PluginManager>) -> AppState {
        let db: common::db::DatabaseConnection = MockDatabase::new(DatabaseBackend::Postgres)
            .into_connection()
            .into();
        let blob_dir = tempfile::tempdir().expect("create blob tempdir");
        let blob_store = Arc::new(
            FilesystemBlobStore::new(blob_dir.path().join("blobs"), 1024 * 1024)
                .await
                .expect("create blob store"),
        );
        let (metrics, prometheus_registry) =
            common::observability::init_metrics("broccoli-visibility-plugin-query-test");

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
                    url: "mock://visibility-plugin-query-test".to_string(),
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

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn empty_resource_batch_returns_empty_and_calls_no_plugin() {
        let _guard = crate::metrics_test_lock();

        let entry = visibility_plugin_entry("vis-plugin");
        let mut registry_map = HashMap::new();
        registry_map.insert(entry.id.clone(), entry);

        let plugins: Arc<dyn PluginManager> = Arc::new(MockPlugins::never_called(Arc::new(
            RwLock::new(registry_map),
        )));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();

        // A registered visibility querier exists, so if query_plugins reached
        // for the plugin host at all here, MockPlugins::never_called would panic and
        // fail this test - the assertion below only runs if it did not.
        let result = query_plugins(&state, &subject, Action::Read, None, &[], &[], &[])
            .await
            .expect("plugins answered");

        assert_eq!(result, Vec::<Decision>::new());
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn no_registered_queriers_allows_without_calling_any_plugin() {
        let _guard = crate::metrics_test_lock();

        let entry = no_query_plugin_entry("no-queries");
        let mut registry_map = HashMap::new();
        registry_map.insert(entry.id.clone(), entry);

        let plugins: Arc<dyn PluginManager> = Arc::new(MockPlugins::never_called(Arc::new(
            RwLock::new(registry_map),
        )));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1), Resource::Submission(2)];

        let resource_contests = vec![
            ResourceContest {
                id: Some(1),
                phase: None,
                state: ResourceState::default(),
            };
            resources.len()
        ];
        let result = query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &resource_contests,
            &vec![ResourceScope::Unknown; resources.len()],
        )
        .await
        .expect("plugins answered");

        assert_eq!(result, vec![Decision::Allow, Decision::Allow]);
    }

    async fn decide_with_failed_querier(enabled_in_fleet: bool) -> Result<Vec<Decision>, AppError> {
        let mut entry = visibility_plugin_entry("declared-but-failed");
        entry.status = PluginStatus::Failed("deliberate test failure".to_string());
        let mut registry_map = HashMap::new();
        registry_map.insert(entry.id.clone(), entry);

        let plugins: Arc<dyn PluginManager> = Arc::new(MockPlugins::never_called(Arc::new(
            RwLock::new(registry_map),
        )));

        let state = test_app_state(plugins).await;
        state
            .plugin_lifecycle
            .set_desired("declared-but-failed", enabled_in_fleet);
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1), Resource::Submission(2)];

        let resource_contests = vec![
            ResourceContest {
                id: Some(1),
                phase: None,
                state: ResourceState::default(),
            };
            resources.len()
        ];
        query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &resource_contests,
            &vec![ResourceScope::Unknown; resources.len()],
        )
        .await
    }

    /// A plugin that DECLARES a `topic = "visibility"` query but is disabled
    /// fleet-wide has no opinion: it is excluded from `queriers` exactly like
    /// one with no query at all. `MockPlugins::never_called` also proves the
    /// not-`Loaded` plugin is never called.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn declared_querier_that_is_disabled_is_excluded_and_still_allows() {
        let _guard = crate::metrics_test_lock();
        assert_eq!(
            decide_with_failed_querier(false)
                .await
                .expect("plugins answered"),
            vec![Decision::Allow, Decision::Allow]
        );
    }

    /// The same plugin while ENABLED fleet-wide but not `Loaded` on this
    /// replica (failed to load here, or not converged yet) must fail closed:
    /// every other replica is enforcing it, so allowing here would let a
    /// load-balanced request read what the rest of the fleet hides. With no
    /// recorded contest types it governs everything: the submission is
    /// withheld as unavailable, while the contest, a host record, is not.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn declared_querier_that_is_enabled_but_not_loaded_withholds_what_it_governs() {
        let _guard = crate::metrics_test_lock();
        assert_eq!(
            decide_with_failed_querier(true)
                .await
                .expect("the batch is answered"),
            vec![
                Decision::Allow,
                Decision::Withheld {
                    outage: PluginOutage::Unavailable,
                    mask: FieldMask::default(),
                },
            ]
        );
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn poisoned_registry_lock_denies_whole_batch() {
        let _guard = crate::metrics_test_lock();

        let registry: PluginRegistry = Arc::new(RwLock::new(HashMap::new()));
        {
            let registry = registry.clone();
            // Deliberately poison the lock, mirroring how a panic elsewhere
            // in the process (e.g. mid plugin-load) would leave it.
            let _ = std::thread::spawn(move || {
                let _write_guard = registry.write().unwrap();
                panic!("deliberately poisoning the registry lock for this test");
            })
            .join();
        }
        assert!(registry.is_poisoned());

        let plugins: Arc<dyn PluginManager> = Arc::new(MockPlugins::never_called(registry));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1), Resource::Submission(2)];

        let resource_contests = vec![
            ResourceContest {
                id: Some(1),
                phase: None,
                state: ResourceState::default(),
            };
            resources.len()
        ];
        let result = query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &resource_contests,
            &vec![ResourceScope::Unknown; resources.len()],
        )
        .await
        .expect("plugins answered");

        assert_eq!(result, vec![Decision::Deny, Decision::Deny]);
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn two_queriers_allow_and_deny_combine_to_deny() {
        let _guard = crate::metrics_test_lock();

        let registry = registry_with_order(&["plugin-allow", "plugin-deny"]);

        let mut responses = HashMap::new();
        responses.insert(
            "plugin-allow".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Allow {}])),
        );
        responses.insert(
            "plugin-deny".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Deny {}])),
        );

        let plugins: Arc<dyn PluginManager> = Arc::new(canned(registry, responses));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1)];

        let resource_contests = vec![
            ResourceContest {
                id: Some(1),
                phase: None,
                state: ResourceState::default(),
            };
            resources.len()
        ];
        let result = query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &resource_contests,
            &vec![ResourceScope::Unknown; resources.len()],
        )
        .await
        .expect("plugins answered");

        assert_eq!(
            result,
            vec![Decision::Deny],
            "one plugin allowing must not rescue a resource the other denies"
        );
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn two_queriers_redact_different_fields_union_the_mask() {
        let _guard = crate::metrics_test_lock();

        let registry = registry_with_order(&["plugin-redact-a", "plugin-redact-b"]);

        let mut responses = HashMap::new();
        responses.insert(
            "plugin-redact-a".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Redact {
                fields: vec!["result.verdict".to_string()],
            }])),
        );
        responses.insert(
            "plugin-redact-b".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Redact {
                fields: vec!["result.score".to_string()],
            }])),
        );

        let plugins: Arc<dyn PluginManager> = Arc::new(canned(registry, responses));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1)];

        let resource_contests = vec![
            ResourceContest {
                id: Some(1),
                phase: None,
                state: ResourceState::default(),
            };
            resources.len()
        ];
        let result = query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &resource_contests,
            &vec![ResourceScope::Unknown; resources.len()],
        )
        .await
        .expect("plugins answered");

        assert_eq!(
            result,
            vec![Decision::Redact(mask(&["result.verdict", "result.score"]))],
            "two plugins redacting different fields must combine into the UNION \
             of both masks, not either plugin's mask alone"
        );
    }

    // ---------------------------------------------------------------------
    // query_plugins - MAX_MASK_FIELDS enforcement AFTER the fold.
    //
    // `oversized_redact_field_list_denies_whole_batch` above already pins
    // the pre-existing per-response check inside `decisions_from_output`.
    // These two pin the second, separate check: `enforce_mask_cap_post_union`
    // revalidates the cap on the FINAL decision, after `Decision::meet` has
    // unioned every querier's mask together. Each plugin's own answer below
    // is well within the cap individually, so the pre-existing per-response
    // check lets both through - the only thing that can catch an over-cap
    // union is the post-union recheck.
    // ---------------------------------------------------------------------

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn two_queriers_redact_union_over_cap_denies_instead_of_over_redacting() {
        let _guard = crate::metrics_test_lock();

        // Disjoint field sets, 40 fields each (well under MAX_MASK_FIELDS =
        // 64 individually), whose union is 80 fields - over the cap.
        let fields_a: Vec<String> = (0..40).map(|i| format!("a{i}")).collect();
        let fields_b: Vec<String> = (0..40).map(|i| format!("b{i}")).collect();

        let registry = registry_with_order(&["plugin-redact-a", "plugin-redact-b"]);

        let mut responses = HashMap::new();
        responses.insert(
            "plugin-redact-a".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Redact {
                fields: fields_a,
            }])),
        );
        responses.insert(
            "plugin-redact-b".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Redact {
                fields: fields_b,
            }])),
        );

        let plugins: Arc<dyn PluginManager> = Arc::new(canned(registry, responses));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1)];

        let resource_contests = vec![
            ResourceContest {
                id: Some(1),
                phase: None,
                state: ResourceState::default(),
            };
            resources.len()
        ];
        let result = query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &resource_contests,
            &vec![ResourceScope::Unknown; resources.len()],
        )
        .await
        .expect("plugins answered");

        assert_eq!(
            result,
            vec![Decision::Deny],
            "a unioned Redact mask over MAX_MASK_FIELDS must deny the resource - \
             shipping it as Redact would show MORE fields than either plugin's \
             own answer said should be hidden, an under-redaction"
        );
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn two_queriers_redact_union_exactly_at_cap_stays_redact() {
        let _guard = crate::metrics_test_lock();

        // Boundary check for the same fold: a union that lands EXACTLY on
        // MAX_MASK_FIELDS must still ship as `Redact`, not be over-denied by
        // an off-by-one in `enforce_mask_cap_post_union`.
        let fields_a: Vec<String> = (0..32).map(|i| format!("a{i}")).collect();
        let fields_b: Vec<String> = (0..32).map(|i| format!("b{i}")).collect();
        assert_eq!(fields_a.len() + fields_b.len(), MAX_MASK_FIELDS);

        let registry = registry_with_order(&["plugin-redact-a", "plugin-redact-b"]);

        let mut responses = HashMap::new();
        responses.insert(
            "plugin-redact-a".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Redact {
                fields: fields_a,
            }])),
        );
        responses.insert(
            "plugin-redact-b".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Redact {
                fields: fields_b,
            }])),
        );

        let plugins: Arc<dyn PluginManager> = Arc::new(canned(registry, responses));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1)];

        let resource_contests = vec![
            ResourceContest {
                id: Some(1),
                phase: None,
                state: ResourceState::default(),
            };
            resources.len()
        ];
        let result = query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &resource_contests,
            &vec![ResourceScope::Unknown; resources.len()],
        )
        .await
        .expect("plugins answered");

        match &result[0] {
            Decision::Redact(mask) => assert_eq!(
                mask.len(),
                MAX_MASK_FIELDS,
                "a union landing exactly on the cap must not be truncated or denied"
            ),
            other => panic!("expected Redact exactly at the cap, got {other:?}"),
        }
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn two_queriers_registered_in_opposite_order_produce_the_same_result() {
        let _guard = crate::metrics_test_lock();

        // Same plugin ids and canned responses as
        // `two_queriers_allow_and_deny_combine_to_deny`, but inserted into
        // the registry in the OPPOSITE sequence. `PluginRegistry` is a
        // `HashMap`, so this does not force a particular physical traversal
        // order - the point is that `query_plugins` must produce the same
        // answer regardless of that order, i.e. a `break`/early-return after
        // the first querier (which would silently drop whichever plugin the
        // registry happens to visit second) is the exact bug this pins.
        let registry = registry_with_order(&["plugin-deny", "plugin-allow"]);

        let mut responses = HashMap::new();
        responses.insert(
            "plugin-allow".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Allow {}])),
        );
        responses.insert(
            "plugin-deny".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Deny {}])),
        );

        let plugins: Arc<dyn PluginManager> = Arc::new(canned(registry, responses));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1)];

        let resource_contests = vec![
            ResourceContest {
                id: Some(1),
                phase: None,
                state: ResourceState::default(),
            };
            resources.len()
        ];
        let result = query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &resource_contests,
            &vec![ResourceScope::Unknown; resources.len()],
        )
        .await
        .expect("plugins answered");

        assert_eq!(
            result,
            vec![Decision::Deny],
            "registering the same two plugins in the opposite order must give a \
             byte-identical result"
        );
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn middle_querier_trap_denies_whole_batch_despite_other_two_allowing() {
        let _guard = crate::metrics_test_lock();

        let registry = registry_with_order(&["plugin-a", "plugin-b-trap", "plugin-c"]);

        let mut responses = HashMap::new();
        responses.insert(
            "plugin-a".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Allow {}])),
        );
        responses.insert("plugin-b-trap".to_string(), CannedResponse::Trap);
        responses.insert(
            "plugin-c".to_string(),
            CannedResponse::Ok(canned_output(vec![WireDecision::Allow {}])),
        );

        let plugins: Arc<dyn PluginManager> = Arc::new(canned(registry, responses));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1)];

        let resource_contests = vec![
            ResourceContest {
                id: Some(1),
                phase: None,
                state: ResourceState::default(),
            };
            resources.len()
        ];
        let result = query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &resource_contests,
            &vec![ResourceScope::Unknown; resources.len()],
        )
        .await
        .expect("plugins answered");

        assert_eq!(
            result,
            vec![Decision::Deny],
            "one plugin trapping must deny the whole batch even though the \
             other two allowed - the third querier's response cannot rescue it"
        );
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn an_unavailable_querier_withholds_what_it_governs_instead_of_denying_it() {
        let _guard = crate::metrics_test_lock();

        let registry = registry_with_order(&["plugin-allow", "plugin-busy"]);
        let mut responses = HashMap::new();
        responses.insert(
            "plugin-allow".to_string(),
            CannedResponse::Ok(canned_output(vec![
                WireDecision::Allow {},
                WireDecision::Allow {},
            ])),
        );
        responses.insert("plugin-busy".to_string(), CannedResponse::Unavailable);
        let plugins: Arc<dyn PluginManager> = Arc::new(canned(registry, responses));

        let state = test_app_state(plugins).await;
        let subject = Subject::anonymous();
        let resources = vec![Resource::Contest(1), Resource::Submission(2)];
        let contest = ResourceContest {
            id: Some(1),
            phase: None,
            state: ResourceState::default(),
        };
        let result = query_plugins(
            &state,
            &subject,
            Action::Read,
            Some(1),
            &resources,
            &[contest, contest],
            &[ResourceScope::Unknown, ResourceScope::Unknown],
        )
        .await
        .expect("the batch is answered");
        assert_eq!(
            result,
            vec![
                Decision::Allow,
                Decision::Withheld {
                    outage: PluginOutage::Unavailable,
                    mask: FieldMask::default(),
                },
            ]
        );
    }

    /// A plugin that answers `answer` on every resource while `up`, and
    /// cannot answer otherwise, counting the calls it gets.
    fn counting(
        registry: PluginRegistry,
        answer: Arc<std::sync::Mutex<WireDecision>>,
        up: Arc<std::sync::atomic::AtomicBool>,
        calls: Arc<std::sync::atomic::AtomicUsize>,
    ) -> MockPlugins {
        use std::sync::atomic::Ordering;
        MockPlugins::new(registry, move |plugin_id, func_name, input| {
            calls.fetch_add(1, Ordering::SeqCst);
            if !up.load(Ordering::SeqCst) {
                return Err(PluginError::Unavailable {
                    plugin_id: plugin_id.to_string(),
                    func_name: func_name.to_string(),
                });
            }
            let input: VisibilityQueryInput = serde_json::from_slice(input).expect("query input");
            Ok(canned_output(
                input
                    .resources
                    .iter()
                    .map(|_| answer.lock().expect("answer lock").clone())
                    .collect(),
            ))
        })
    }

    fn signed_in(user_id: i32) -> Subject {
        let mut subject = Subject::anonymous();
        subject.user_id = Some(user_id);
        subject.authenticated = true;
        subject
    }

    async fn ask(state: &AppState, subject: &Subject, rows: ResourceState) -> Vec<Decision> {
        let resources = vec![Resource::Submission(2)];
        query_plugins(
            state,
            subject,
            Action::Read,
            None,
            &resources,
            &[ResourceContest {
                id: Some(1),
                phase: None,
                state: rows,
            }],
            &[ResourceScope::Unknown],
        )
        .await
        .expect("the batch is answered")
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn an_unchanged_query_is_answered_without_calling_the_plugin_again() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let _guard = crate::metrics_test_lock();

        let up = Arc::new(AtomicBool::new(true));
        let calls = Arc::new(AtomicUsize::new(0));
        let plugins: Arc<dyn PluginManager> = Arc::new(counting(
            registry_with_order(&["plugin-redact"]),
            Arc::new(std::sync::Mutex::new(WireDecision::Redact {
                fields: vec!["score".to_string()],
            })),
            up,
            calls.clone(),
        ));
        let state = test_app_state(plugins).await;
        let viewer = signed_in(5);
        let redacted = vec![Decision::Redact(mask(&["score"]))];

        assert_eq!(ask(&state, &viewer, ResourceState(1)).await, redacted);
        assert_eq!(ask(&state, &viewer, ResourceState(1)).await, redacted);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "the second read is answered from the first"
        );

        // Each thing the answer depends on asks the plugin again.
        ask(&state, &viewer, ResourceState(2)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 2, "the submission changed");
        ask(&state, &signed_in(6), ResourceState(2)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 3, "another viewer");
        state.plugin_config_cache.clear();
        ask(&state, &viewer, ResourceState(2)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 4, "the configuration changed");
        state.shared_reads.forget("plugin-redact");
        ask(&state, &viewer, ResourceState(2)).await;
        assert_eq!(
            calls.load(Ordering::SeqCst),
            5,
            "a route of the plugin wrote"
        );
        ask(&state, &viewer, ResourceState(2)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 5);
    }

    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn a_querier_that_cannot_answer_never_shows_more_than_the_outage() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let _guard = crate::metrics_test_lock();

        let answer = Arc::new(std::sync::Mutex::new(WireDecision::Allow {}));
        let up = Arc::new(AtomicBool::new(true));
        let plugins: Arc<dyn PluginManager> = Arc::new(counting(
            registry_with_order(&["plugin-busy"]),
            answer.clone(),
            up.clone(),
            Arc::new(AtomicUsize::new(0)),
        ));
        let mut inner = (*test_app_state(plugins).await).clone();
        // Never reused while the plugin answers, so every read calls it.
        inner.visibility_answers = crate::visibility::PluginAnswers::new(
            std::time::Duration::ZERO,
            std::time::Duration::from_secs(60),
        );
        let state = AppState::from(inner);
        let viewer = signed_in(5);
        let withheld = |fields: &[&str]| Decision::Withheld {
            outage: PluginOutage::Unavailable,
            mask: mask(fields),
        };

        // What it answered while it could, for three states of the
        // submission.
        let answers = [
            (ResourceState(1), WireDecision::Allow {}),
            (
                ResourceState(2),
                WireDecision::Redact {
                    fields: vec!["score".to_string()],
                },
            ),
            (ResourceState(3), WireDecision::Deny {}),
        ];
        for (rows, wire) in &answers {
            *answer.lock().expect("answer lock") = wire.clone();
            ask(&state, &viewer, *rows).await;
        }

        up.store(false, Ordering::SeqCst);
        assert_eq!(
            ask(&state, &viewer, ResourceState(1)).await,
            vec![withheld(&[])],
            "an earlier Allow may predate a freeze: the outage stands"
        );
        assert_eq!(
            ask(&state, &viewer, ResourceState(2)).await,
            vec![withheld(&["score"])],
            "an earlier Redact keeps its mask on top of the outage"
        );
        assert_eq!(
            ask(&state, &viewer, ResourceState(3)).await,
            vec![withheld(&[])],
            "an earlier Deny does not make the outage a denial"
        );
        assert_eq!(
            ask(&state, &viewer, ResourceState(4)).await,
            vec![withheld(&[])],
            "it never answered for this state of the submission"
        );
    }

    /// A querier that declares the kinds it decides is asked about those
    /// kinds only: every other resource follows the host's rules alone, and
    /// it narrows no list of another kind.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn a_querier_is_asked_only_about_the_kinds_it_decides() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let _guard = crate::metrics_test_lock();

        let entry = visibility_plugin_entry_deciding(
            "plugin-submissions",
            vec![VisibilityKind::Submission],
        );
        let registry = Arc::new(RwLock::new(HashMap::from([(entry.id.clone(), entry)])));
        let calls = Arc::new(AtomicUsize::new(0));
        let plugins: Arc<dyn PluginManager> = Arc::new(counting(
            registry,
            Arc::new(std::sync::Mutex::new(WireDecision::Deny {})),
            Arc::new(AtomicBool::new(true)),
            calls.clone(),
        ));
        let state = test_app_state(plugins).await;
        let resources = [
            Resource::Clarification(3),
            Resource::Contest(1),
            Resource::Submission(2),
        ];
        let in_contest = ResourceContest {
            id: Some(1),
            ..Default::default()
        };

        let decisions = query_plugins(
            &state,
            &signed_in(5),
            Action::Read,
            Some(1),
            &resources,
            &[in_contest; 3],
            &vec![ResourceScope::Unknown; 3],
        )
        .await
        .expect("the batch is answered");
        assert_eq!(
            decisions,
            vec![Decision::Allow, Decision::Allow, Decision::Deny]
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let unknown = ResourceScope::Unknown;
        assert!(plugins_may_narrow(
            &state,
            &unknown,
            VisibilityKind::Submission
        ));
        assert!(!plugins_may_narrow(
            &state,
            &unknown,
            VisibilityKind::Clarification
        ));
        assert!(!plugins_may_narrow(
            &state,
            &unknown,
            VisibilityKind::Contest
        ));
    }
}

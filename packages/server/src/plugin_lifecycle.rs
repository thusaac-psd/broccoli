//! Fleet-wide plugin lifecycle.
//!
//! Several identical server replicas share one database, so a plugin's
//! lifecycle cannot live in any one process. The desired state is the
//! `plugin` table: `is_enabled`, the published source (bundled files or an
//! uploaded archive, see [`crate::plugin_distribution`]), plus a `generation`
//! that every lifecycle change (enable, disable, reload, upload, removing an
//! upload) bumps. Each replica converges its local registry onto that table:
//!
//! - [`run`] polls the table every [`RECONCILE_INTERVAL`] and applies any row
//!   whose generation this replica has not applied yet. The table holds one
//!   row per installed plugin, so a poll is one tiny indexless scan.
//! - The admin endpoints call the `enable` / `disable` / `reload` /
//!   `reload_all` / `install` / `remove_upload` functions here, which apply
//!   the change on the serving replica first and only then publish it (one
//!   write to the row), so a change that cannot even load here never reaches
//!   the rest of the fleet. Every peer then picks it up on its next poll. A row that
//!   disappears (an upload removed with no bundled copy to fall back to)
//!   unloads the plugin everywhere.
//!
//! A local failure stays local: an `init()` that fails is retried with
//! exponential backoff instead of leaving the plugin `Failed` until restart,
//! and nothing fleet-wide (timers, rows) is ever deleted because of it.
//! [`not_ready`] reports plugins that are desired but not loaded here, for
//! the health endpoints and the visibility kernel's fail-closed check.
//!
//! All of this is plugin-agnostic: the host only knows ids, the enabled flag,
//! and what each manifest declares.

use crate::providers::{Needs, Provided, Provides};
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use broccoli_api_types::visibility::{ClosedBy, ClosedLanguage, PluginOutage};
use broccoli_server_sdk::types::SampleCheck;
use plugin_core::error::PluginError;
use plugin_core::registry::PluginStatus;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, EntityTrait, Statement};

use crate::entity::plugin as plugin_entity;
use crate::error::AppError;
use crate::models::plugin::{ReloadAllResponse, ReloadFailure};
use crate::plugin_archive::PluginArchive;
use crate::plugin_distribution::{self, PluginSource};
use crate::plugin_fleet::{self, ReplicaPluginState, ReplicaPluginStatus, ReplicaReport};
use crate::plugin_id::PluginId;
use crate::state::AppState;
use crate::utils::plugin::{
    self as plugin_utils, Fingerprint, LoadFailure, PluginActivationFailure,
    purge_plugin_registrations,
};

/// How often every replica re-reads the desired plugin state.
pub const RECONCILE_INTERVAL: Duration = Duration::from_secs(5);

/// First retry delay after a failed load; doubles per consecutive failure.
const RETRY_BASE: Duration = Duration::from_secs(5);
/// Ceiling for the retry delay, so a plugin that recovers is picked up within
/// a few minutes.
const RETRY_MAX: Duration = Duration::from_secs(300);

/// Per-replica plugin lifecycle state, shared through [`AppState`].
#[derive(Default)]
pub struct PluginLifecycle {
    /// What this replica has applied, per plugin. The mutex also serializes
    /// every local apply: the reconcile loop and admin requests never load or
    /// unload a plugin concurrently.
    applied: tokio::sync::Mutex<HashMap<String, Applied>>,
    /// The desired `is_enabled` per plugin as of the last apply. Read on hot
    /// paths (visibility, health), so it is a plain lock over a small map.
    desired: RwLock<HashMap<String, bool>>,
    /// This replica's latest report (also read by [`not_ready`]), and
    /// whether it reached the `plugin_replica` row.
    reported: std::sync::Mutex<Option<Reported>>,
    /// The recorded [`Governs`] per plugin, as of the last reconcile.
    governs: RwLock<HashMap<String, Governs>>,
    /// Each plugin's recorded display name per locale (`plugin.names`), as
    /// of the last reconcile.
    names: RwLock<HashMap<String, std::collections::BTreeMap<String, String>>>,
    /// What the live replicas have loaded, each key with the plugins that
    /// registered it on one of them, as of the last reconcile
    /// (`plugin_replica.provides`); `None` before the first read.
    fleet_loaded: RwLock<Option<crate::providers::Loaded>>,
    /// The plugins a live replica serves, this one's included, as of the
    /// last reconcile (`plugin_replica.plugins`); `None` before the first
    /// read.
    fleet_serving: RwLock<Option<std::collections::BTreeSet<String>>>,
    /// This replica's server id and each other live replica's id and latest
    /// report, as of the last reconcile, for the fleet decision
    /// ([`Self::decision`]).
    fleet_peers: RwLock<Option<FleetPeers>>,
    /// The generation each plugin was last published at, as of the last
    /// reconcile (`plugin.generation`).
    generations: RwLock<HashMap<String, i64>>,
    /// Set by [`stop`] at shutdown: no further report writes.
    stopped: std::sync::atomic::AtomicBool,
}

/// This replica's id and its live peers' reports ([`PluginLifecycle::decision`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct FleetPeers {
    pub server_id: String,
    pub peers: Vec<(String, ReplicaReport)>,
}

struct Reported {
    report: ReplicaReport,
    provides: crate::providers::Loaded,
    /// Whether a write of an equal report succeeded.
    written: bool,
}

#[derive(Debug, Clone)]
struct Applied {
    generation: i64,
    enabled: bool,
    /// Set while the last load of this generation failed.
    retry: Option<Retry>,
    /// Set when that failed load was a reload and the previously loaded
    /// version is still serving: the error the new version failed with.
    kept_previous: Option<String>,
    /// What is loaded here.
    fingerprint: Option<Fingerprint>,
    /// Set when what is loaded here is not what the fleet published (loaded
    /// anyway because nothing else was running here).
    mismatch: Option<String>,
    /// Set when the last load failed before the plugin reached this
    /// replica's registry (its files could not be located or fetched): the
    /// error, since there is no registry entry to carry it.
    unavailable: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Retry {
    attempts: u32,
    at: Instant,
}

#[derive(Debug, Clone)]
struct Desired {
    enabled: bool,
    generation: i64,
    /// What the fleet published for this plugin, if anything yet.
    published: Option<Fingerprint>,
    /// Where the published files come from.
    source: PluginSource,
}

impl Desired {
    fn of(row: &plugin_entity::Model) -> Self {
        Self {
            enabled: row.is_enabled,
            generation: row.generation,
            source: PluginSource::of(row.archive_hash.as_deref()),
            published: row
                .version
                .clone()
                .zip(row.content_hash.clone())
                .map(|(version, hash)| Fingerprint { version, hash }),
        }
    }
}

/// Why `local` is not what the fleet published, if it is not.
fn mismatch(published: Option<&Fingerprint>, local: Option<&Fingerprint>) -> Option<String> {
    let (published, local) = (published?, local?);
    (published.hash != local.hash).then(|| {
        format!(
            "this server's files (v{}, {}) differ from the published version (v{}, {})",
            local.version,
            &local.hash[..12.min(local.hash.len())],
            published.version,
            &published.hash[..12.min(published.hash.len())],
        )
    })
}

/// What a plugin governs, recorded fleet-wide whenever a replica loads it.
/// A replica that cannot load the plugin (it failed, or the files are not
/// on its disk) uses this to fail closed for exactly what the plugin would
/// have decided, instead of for everything or nothing, and to name the
/// identifiers the plugin last provided.
///
/// One shape on both sides: Rust needs every key (`visibility` and each
/// kind's list, named by `providers::field`), and the `plugin_governs_shape`
/// check (migrations m0017, m0025) stores only rows with exactly those keys, so the
/// SQL that reads `plugin.governs` and this struct never see different rows.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Governs {
    /// It declares a `[[server.queries]] topic = "visibility"`.
    pub visibility: bool,
    /// The contest types, problem types, checker formats and languages its
    /// `init()` registered, each sorted.
    #[serde(flatten)]
    pub provides: Provides,
    /// The problem types it registered an evaluator for that uses no
    /// checker (`uses_checker` false), sorted: work on them needs no checker
    /// plugin.
    pub unchecked_problem_types: Vec<String>,
    /// The hooks its manifest declares (`[[server.hooks]]`), as topic and
    /// scope, sorted and without repeats: a replica that does not load it
    /// still knows which background events it is owed
    /// ([`PluginLifecycle::hook_plugins`]).
    pub hooks: Vec<HookTopic>,
    /// The config namespaces its manifest declares judging reads
    /// (`ConfigNamespace::is_judging_input`), sorted: a change to one of
    /// their stored configs counts in the inputs version of the problems it
    /// reaches (the `broccoli_inputs_changed` trigger, migration m0018).
    pub judging_inputs: Vec<String>,
    /// The languages its `checker_source` namespace compiles in, by file
    /// extension, for each checker format whose checker compiles it
    /// (`ConfigNamespace::checker_languages`, `compiles`), sorted: a
    /// problem's checker language is derived from them and its stored source
    /// wherever it is needed (`providers::checker_language_sql`).
    pub checker_languages: Vec<CheckerLanguage>,
    /// The config namespaces its manifest declares, each with the scopes it
    /// is configured at, sorted: a replica that does not serve it still lists
    /// each of them at a target, withheld, with why.
    pub config_namespaces: Vec<DeclaredNamespace>,
    /// The kinds of resource its visibility query declares deciding outside
    /// any contest (`[[server.queries]] outside_contest`), sorted: while it
    /// cannot answer, only these stay withheld when read outside its
    /// contests.
    pub outside_contest: Vec<plugin_core::manifest::VisibilityKind>,
    /// The contest types its manifest declares judge practice
    /// (`[server] practice_contest_types`), sorted: a type judges a problem
    /// outside any contest only when its fleet-wide provider lists it here
    /// ([`PluginLifecycle::judges_practice`]).
    pub practice_contest_types: Vec<String>,
}

/// One config namespace a manifest declares, with the scopes it is
/// configured at ([`Governs::config_namespaces`]).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct DeclaredNamespace {
    pub namespace: String,
    /// The scopes, each as `ConfigScope::as_str` names it, sorted.
    pub scopes: Vec<String>,
}

/// The config namespaces `manifest` declares, as [`Governs::config_namespaces`]
/// records them.
pub fn declared_config_namespaces(
    manifest: &plugin_core::manifest::PluginManifest,
) -> Vec<DeclaredNamespace> {
    let mut namespaces: Vec<DeclaredNamespace> = manifest
        .config
        .iter()
        .map(|(namespace, declared)| {
            let mut scopes: Vec<String> = declared
                .scopes
                .iter()
                .map(|s| s.as_str().to_string())
                .collect();
            scopes.sort();
            scopes.dedup();
            DeclaredNamespace {
                namespace: namespace.clone(),
                scopes,
            }
        })
        .collect();
    namespaces.sort();
    namespaces
}

/// The kinds `manifest`'s visibility query declares deciding outside any
/// contest, as [`Governs::outside_contest`] records them.
pub fn declared_outside_contest(
    manifest: &plugin_core::manifest::PluginManifest,
) -> Vec<plugin_core::manifest::VisibilityKind> {
    let mut kinds: Vec<_> = manifest
        .server
        .iter()
        .flat_map(|server| &server.queries)
        .filter(|query| query.topic == "visibility")
        .flat_map(|query| query.outside_contest.iter().copied())
        .collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

/// One extension a plugin's checker source compiles in a language, for one
/// checker format whose checker compiles the source.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct CheckerLanguage {
    /// The checker format whose checker compiles the source
    /// (`ConfigNamespace::compiles`).
    pub format: String,
    /// The `checker_source` namespace.
    pub namespace: String,
    /// A primary file's extension, without the dot, in lower case.
    pub extension: String,
    /// The language a primary file with it compiles in.
    pub language: String,
}

/// The checker languages `manifest` declares, as [`Governs::checker_languages`]
/// records them.
pub fn declared_checker_languages(
    manifest: &plugin_core::manifest::PluginManifest,
) -> Vec<CheckerLanguage> {
    let mut languages: Vec<CheckerLanguage> = manifest
        .config
        .iter()
        .filter(|(_, namespace)| namespace.checker_source)
        .flat_map(|(name, namespace)| {
            namespace.compiles.iter().flat_map(move |format| {
                namespace
                    .checker_languages
                    .iter()
                    .flat_map(move |(language, extensions)| {
                        extensions.iter().map(move |extension| CheckerLanguage {
                            format: format.clone(),
                            namespace: name.clone(),
                            extension: extension.trim_start_matches('.').to_ascii_lowercase(),
                            language: language.clone(),
                        })
                    })
            })
        })
        .collect();
    languages.sort();
    languages.dedup();
    languages
}

/// One topic a plugin hooks, and where its hook runs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct HookTopic {
    pub topic: String,
    pub scope: plugin_core::hook::HookScope,
}

/// The config namespaces `manifest` declares judging reads, as
/// [`Governs::judging_inputs`] records them.
pub fn declared_judging_inputs(manifest: &plugin_core::manifest::PluginManifest) -> Vec<String> {
    let mut inputs: Vec<String> = manifest
        .config
        .iter()
        .filter(|(_, namespace)| namespace.is_judging_input())
        .map(|(name, _)| name.clone())
        .collect();
    inputs.sort();
    inputs
}

/// The hooks `manifest` declares, as [`Governs::hooks`] records them.
pub fn declared_hooks(manifest: &plugin_core::manifest::PluginManifest) -> Vec<HookTopic> {
    let mut hooks: Vec<HookTopic> = manifest
        .server
        .iter()
        .flat_map(|server| &server.hooks)
        .map(|decl| HookTopic {
            topic: decl.topic.clone(),
            scope: decl.scope,
        })
        .collect();
    hooks.sort();
    hooks.dedup();
    hooks
}

/// What closes new work on a problem ([`PluginLifecycle::problem_closure`]):
/// the `closed_by` and `closed_languages` of its response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProblemClosure {
    pub closed_by: Option<ClosedBy>,
    pub closed_languages: Vec<ClosedLanguage>,
}

/// A plugin that is enabled fleet-wide but not loaded on this replica.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginNotReady {
    /// Plugin id.
    pub id: String,
    /// Why it is not loaded here.
    pub reason: String,
}

impl Retry {
    /// The retry after one more failed attempt (following `previous`, if the
    /// last attempt failed too).
    fn after(previous: Option<Retry>, now: Instant) -> Self {
        let attempts = previous.map_or(1, |r| r.attempts.saturating_add(1));
        Retry {
            attempts,
            at: now + retry_delay(attempts),
        }
    }
}

fn retry_delay(attempts: u32) -> Duration {
    common::retry::doubling_backoff(attempts, RETRY_BASE, RETRY_MAX)
}

impl PluginLifecycle {
    /// Whether `plugin_id` is enabled in the desired state this replica last
    /// applied. Unknown ids are not enabled.
    /// Whether the fleet has `plugin_id` (its `plugin` row, enabled or not),
    /// as of the last apply, whether or not this replica has its files.
    pub fn is_known(&self, plugin_id: &str) -> bool {
        self.desired.read().is_ok_and(|d| d.contains_key(plugin_id))
    }

    pub fn is_desired_enabled(&self, plugin_id: &str) -> bool {
        self.desired
            .read()
            .map(|d| d.get(plugin_id).copied().unwrap_or(false))
            .unwrap_or(false)
    }

    /// A lifecycle whose latest report is `report`.
    #[cfg(test)]
    pub(crate) fn reporting(report: ReplicaReport) -> Self {
        let lifecycle = Self::default();
        *lifecycle.reported.lock().unwrap() = Some(Reported {
            report,
            provides: Default::default(),
            written: false,
        });
        lifecycle
    }

    pub(crate) fn desired_enabled_ids(&self) -> Vec<String> {
        self.desired
            .read()
            .map(|d| {
                d.iter()
                    .filter(|(_, enabled)| **enabled)
                    .map(|(id, _)| id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every plugin the fleet's desired state names, with whether it is
    /// enabled.
    pub(crate) fn desired_plugins(&self) -> Vec<(String, bool)> {
        self.desired
            .read()
            .map(|d| {
                d.iter()
                    .map(|(id, enabled)| (id.clone(), *enabled))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// What `plugin_id` governs, as recorded by the replica that last loaded
    /// it; `None` if no replica ever has.
    pub fn governs(&self, plugin_id: &str) -> Option<Governs> {
        self.governs.read().ok()?.get(plugin_id).cloned()
    }

    /// Where a problem of checker format `format` stores its checker source:
    /// the plugin that provides the format fleet-wide and its
    /// `checker_source` namespace, when that plugin's checker compiles one
    /// for the format (`ConfigNamespace::compiles`).
    pub fn checker_source_of(&self, format: &str) -> Option<(String, String)> {
        let crate::providers::FleetProvider::Plugin(plugin_id) =
            self.provider(Provided::CheckerFormat, format)
        else {
            return None;
        };
        let namespace = self
            .governs(&plugin_id)?
            .checker_languages
            .into_iter()
            .find(|language| language.format == format)?
            .namespace;
        Some((plugin_id, namespace))
    }

    /// What keeps a submission with `needs`, in `status`, parked, if
    /// anything: one not yet finished that cannot run now
    /// ([`Self::closed_by`]) waits queued until a provider is enabled (see
    /// `providers::runnable`).
    pub fn parked_by(
        &self,
        needs: Needs<'_>,
        status: common::SubmissionStatus,
    ) -> Option<ClosedBy> {
        if status.is_terminal() {
            return None;
        }
        self.closed_by(needs)
    }

    /// What keeps work with `needs` from running: for the first of its
    /// keys, in [`crate::providers::KINDS`] order, that cannot run, the
    /// plugin and why, with what it provides for the work. A key whose
    /// providers are all disabled is closed by the first of them
    /// ([`Self::disabled_provider`], `Disabled`); a key whose fleet-wide
    /// provider ([`Self::provider`]) is loaded on no live replica is closed
    /// by that provider (`NotLoaded`), so the work waits for a replica that
    /// loads it. `None` when every key can run, or was never recorded by any
    /// plugin. `providers::runnable` states the same rule in SQL.
    pub fn closed_by(&self, needs: Needs<'_>) -> Option<ClosedBy> {
        needs
            .each()
            .into_iter()
            .find_map(|(provides, key)| self.key_closure(provides, key))
    }

    /// What keeps work needing `key` (a `provides` key) from running, if
    /// anything: the one closure rule for a single key, which every reader
    /// of a closure applies ([`Self::closed_by`], [`Self::problem_closure`],
    /// [`contest_type_outage`]). Every provider disabled closes it by the
    /// first of them (`Disabled`); a fleet-wide provider loaded on no live
    /// replica closes it by that provider (`NotLoaded`).
    pub fn key_closure(&self, provides: Provided, key: &str) -> Option<ClosedBy> {
        use crate::providers::FleetProvider;
        use broccoli_api_types::visibility::ClosedReason;
        match self.provider(provides, key) {
            FleetProvider::Plugin(plugin_id) => (!self.loaded_somewhere(provides, key, &plugin_id))
                .then_some(ClosedBy {
                    plugin_id,
                    provides,
                    reason: ClosedReason::NotLoaded,
                }),
            FleetProvider::Closed => {
                self.disabled_provider(provides, key)
                    .map(|plugin_id| ClosedBy {
                        plugin_id,
                        provides,
                        reason: ClosedReason::Disabled,
                    })
            }
            FleetProvider::Unknown => None,
        }
    }

    /// Whether `plugin_id` has `key` (of `kind`) loaded on a live replica,
    /// as of the last reconcile's read of the fleet. Before the first read
    /// every provider counts as loaded somewhere, so a replica that just
    /// started refuses nothing it cannot judge yet.
    pub fn loaded_somewhere(&self, kind: Provided, key: &str, plugin_id: &str) -> bool {
        self.fleet_loaded
            .read()
            .ok()
            .and_then(|loaded| loaded.as_ref().map(|l| l.has(kind, key, plugin_id)))
            .unwrap_or(true)
    }

    /// Whether `plugin_id` is loaded on no live replica: no live replica,
    /// this one included, reports serving it, as of the last reconcile's
    /// read of the fleet. Before the first read every plugin counts as
    /// loaded somewhere.
    pub fn loaded_nowhere(&self, plugin_id: &str) -> bool {
        self.fleet_serving
            .read()
            .ok()
            .and_then(|serving| serving.as_ref().map(|s| !s.contains(plugin_id)))
            .unwrap_or(false)
    }

    /// Records the plugins a live replica serves (see
    /// [`Self::loaded_nowhere`]).
    pub(crate) fn set_fleet_serving(&self, serving: std::collections::BTreeSet<String>) {
        if let Ok(mut slot) = self.fleet_serving.write() {
            *slot = Some(serving);
        }
    }

    /// Records what the live replicas have loaded (see
    /// [`Self::loaded_somewhere`]).
    pub(crate) fn set_fleet_loaded(&self, loaded: crate::providers::Loaded) {
        if let Ok(mut slot) = self.fleet_loaded.write() {
            *slot = Some(loaded);
        }
    }

    /// Records this replica's id and each other live replica's latest report
    /// (see [`Self::decision`]).
    pub(crate) fn set_fleet_peers(&self, peers: FleetPeers) {
        if let Ok(mut slot) = self.fleet_peers.write() {
            *slot = Some(peers);
        }
    }

    /// Records the generation each plugin was last published at.
    pub(crate) fn set_generation(&self, plugin_id: &str, generation: i64) {
        if let Ok(mut map) = self.generations.write() {
            map.insert(plugin_id.to_string(), generation);
        }
    }

    /// The plugins this replica serves, as its latest report says
    /// ([`ReplicaPluginStatus::serves`]); `None` before its first report.
    pub fn serving_here(&self) -> Option<std::collections::BTreeSet<String>> {
        let reported = self.reported.lock().ok()?;
        reported.as_ref().map(|r| plugin_fleet::serving(&r.report))
    }

    /// Each enabled plugin with the generation it was last published at.
    pub fn enabled_generations(&self) -> std::collections::BTreeMap<String, i64> {
        let generations = self
            .generations
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        self.desired_enabled_ids()
            .into_iter()
            .map(|id| {
                let generation = generations.get(&id).copied().unwrap_or(0);
                (id, generation)
            })
            .collect()
    }

    /// The fleet decision (`crate::fleet_decision`) over this replica's
    /// latest report and its live peers' reports as of the last reconcile:
    /// the one decision readiness ([`Self::ready`]), admission
    /// ([`Self::outage`]) and the admin overview read. `None` before this
    /// replica's first report or the first read of the fleet.
    pub fn decision(&self) -> Option<crate::fleet_decision::Decision> {
        use crate::fleet_decision::{Decision, Replica};
        let here = self.reported.lock().ok()?.as_ref()?.report.clone();
        let fleet = self.fleet_peers.read().ok()?.clone()?;
        let mut replicas = vec![Replica {
            server_id: &fleet.server_id,
            report: &here,
        }];
        replicas.extend(
            fleet
                .peers
                .iter()
                .map(|(server_id, report)| Replica { server_id, report }),
        );
        Some(Decision::of(&self.enabled_generations(), &replicas))
    }

    /// Whether this replica should take browsers, by the fleet decision.
    /// Ready before its first report or the first read of the fleet.
    pub fn ready(&self) -> bool {
        let Some(decision) = self.decision() else {
            return true;
        };
        let Ok(fleet) = self.fleet_peers.read() else {
            return true;
        };
        fleet
            .as_ref()
            .and_then(|f| decision.get(&f.server_id))
            .is_none_or(|here| here.ready)
    }

    /// The enabled plugins this replica lacks, settled, while another live
    /// replica serves them in their published version, by the fleet
    /// decision; empty before it is made.
    pub fn missing_here(&self) -> std::collections::BTreeSet<String> {
        let here = self.fleet_peers.read().ok().and_then(|f| f.clone());
        match (self.decision(), here) {
            (Some(decision), Some(fleet)) => decision
                .get(&fleet.server_id)
                .map(|r| r.missing.clone())
                .unwrap_or_default(),
            _ => Default::default(),
        }
    }

    /// Whether a ready replica other than this one serves `plugin_id` in its
    /// published version, by the fleet decision: the gateway can send a
    /// request this replica cannot serve to it.
    fn served_by_ready_peer(&self, plugin_id: &str) -> bool {
        let here = self.fleet_peers.read().ok().and_then(|f| f.clone());
        match (self.decision(), here) {
            (Some(decision), Some(fleet)) => {
                decision.served_by_ready_peer(&fleet.server_id, plugin_id)
            }
            _ => false,
        }
    }

    /// Whether this replica is still applying `plugin_id`'s newest publish,
    /// by its latest report.
    fn settling_here(&self, plugin_id: &str) -> bool {
        let generation = self
            .generations
            .read()
            .ok()
            .and_then(|g| g.get(plugin_id).copied())
            .unwrap_or(0);
        let Ok(reported) = self.reported.lock() else {
            return true;
        };
        match reported.as_ref().map(|r| r.report.get(plugin_id)) {
            None | Some(None) => true,
            Some(Some(state)) => {
                state.generation < generation || state.status == ReplicaPluginStatus::Unloaded
            }
        }
    }

    /// How this replica serves `plugin_id`, by the one decision: in its
    /// published version, in an outdated or mismatched copy, or not, and
    /// then why ([`Self::outage`]). Every path that needs a plugin here (a
    /// route, a config write, a submit) answers by it.
    pub fn served_here(&self, plugin_id: &str) -> ServedHere {
        let status = self
            .reported
            .lock()
            .ok()
            .and_then(|r| r.as_ref()?.report.get(plugin_id).map(|s| s.status));
        match status {
            Some(ReplicaPluginStatus::Loaded) if self.is_desired_enabled(plugin_id) => {
                ServedHere::Published
            }
            Some(ReplicaPluginStatus::Outdated | ReplicaPluginStatus::Mismatched)
                if self.is_desired_enabled(plugin_id) =>
            {
                ServedHere::Outdated
            }
            _ => ServedHere::Out(self.outage(plugin_id)),
        }
    }

    /// What closes new work on a problem whose `needs` name no language yet
    /// (a problem view, before the contestant picks one): each language it
    /// accepts (recorded fleet-wide, and among `accepted` when the problem
    /// names its languages) that is closed ([`Self::key_closure`]: its
    /// providers all disabled, or its provider loaded nowhere), and the work
    /// outright when what it needs besides a language is closed
    /// ([`Self::closed_by`]) or none of its languages is left open (the
    /// first closed one's plugin). A fleet that recorded none of them closes
    /// nothing here.
    pub fn problem_closure(
        &self,
        needs: Needs<'_>,
        accepted: Option<&HashSet<&str>>,
    ) -> ProblemClosure {
        let languages: std::collections::BTreeSet<String> = self
            .governs
            .read()
            .map(|governs| {
                governs
                    .values()
                    .flat_map(|g| g.provides.languages.iter())
                    .filter(|language| accepted.is_none_or(|a| a.contains(language.as_str())))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let closed_languages: Vec<ClosedLanguage> = languages
            .iter()
            .filter_map(|language| {
                Some(ClosedLanguage {
                    language: language.clone(),
                    closed_by: self.key_closure(Provided::Language, language)?,
                })
            })
            .collect();
        let none_open = !languages.is_empty() && closed_languages.len() == languages.len();
        let closed_by = self.closed_by(needs).or_else(|| {
            none_open
                .then(|| closed_languages.first().map(|l| l.closed_by.clone()))
                .flatten()
        });
        ProblemClosure {
            closed_by,
            closed_languages,
        }
    }

    /// The plugin that keeps `key` (a `kind` of key) closed: every plugin
    /// that last registered the key is disabled fleet-wide, and this is the
    /// first of them by id. `None` when an enabled plugin provides the key,
    /// or no plugin ever registered it (an unknown key is not disabled).
    pub fn disabled_provider(&self, kind: Provided, key: &str) -> Option<String> {
        let governs = self.governs.read().ok()?;
        let mut providers: Vec<&String> = governs
            .iter()
            .filter(|(_, g)| g.provides.provides(kind, key))
            .map(|(id, _)| id)
            .collect();
        if providers.iter().any(|id| self.is_desired_enabled(id)) {
            return None;
        }
        providers.sort();
        providers.first().map(|id| (*id).clone())
    }

    /// Who resolves `key` (a `kind` of key) fleet-wide: the enabled plugin
    /// providing it whose id sorts first; `Closed` when every plugin that
    /// recorded it is disabled; `Unknown` when none ever recorded it. The
    /// one rule every replica resolves a key by (see `providers::resolve`);
    /// `providers::provider` states it in SQL.
    /// Whether `contest_type` judges practice, a submission to a problem
    /// outside any contest: its fleet-wide provider's manifest declares it
    /// (`Governs::practice_contest_types`). While every provider is disabled,
    /// whether the plugins that record it declare it; a type no plugin
    /// records is not refused here (an unknown key is never closed: whoever
    /// takes its work fails it visibly).
    pub fn judges_practice(&self, contest_type: &str) -> bool {
        use crate::providers::FleetProvider;
        let provider = self.provider(Provided::ContestType, contest_type);
        let Ok(governs) = self.governs.read() else {
            return true;
        };
        let declares = |g: &Governs| g.practice_contest_types.iter().any(|t| t == contest_type);
        match provider {
            FleetProvider::Plugin(id) => governs.get(&id).is_some_and(declares),
            FleetProvider::Closed => governs
                .values()
                .filter(|g| g.provides.provides(Provided::ContestType, contest_type))
                .any(declares),
            FleetProvider::Unknown => true,
        }
    }

    pub fn provider(&self, kind: Provided, key: &str) -> crate::providers::FleetProvider {
        use crate::providers::FleetProvider;
        let Ok(governs) = self.governs.read() else {
            return FleetProvider::Unknown;
        };
        let mut recorded = false;
        let mut first: Option<&String> = None;
        for (id, g) in governs.iter() {
            if !g.provides.provides(kind, key) {
                continue;
            }
            recorded = true;
            if self.is_desired_enabled(id) && first.is_none_or(|f| id < f) {
                first = Some(id);
            }
        }
        match (first, recorded) {
            (Some(id), _) => FleetProvider::Plugin(id.clone()),
            (None, true) => FleetProvider::Closed,
            (None, false) => FleetProvider::Unknown,
        }
    }

    /// What work of `contest_type` on `problem`, in `language` (none for the
    /// problem alone), needs: exactly the plugins it uses. Its problem's
    /// checker format is a need unless the problem type's fleet-wide
    /// evaluator declared it uses no checker. `providers::sql_needs` states
    /// the same in SQL.
    pub fn needs<'a>(
        &self,
        contest_type: &'a str,
        problem_type: &'a str,
        checker_format: &'a str,
        language: Option<&'a str>,
        checker_language: Option<&'a str>,
    ) -> Needs<'a> {
        use crate::providers::FleetProvider;
        let unchecked = match self.provider(Provided::ProblemType, problem_type) {
            FleetProvider::Plugin(evaluator) => self
                .governs(&evaluator)
                .is_some_and(|g| g.unchecked_problem_types.iter().any(|t| t == problem_type)),
            FleetProvider::Closed | FleetProvider::Unknown => false,
        };
        let checker_format = (!unchecked).then_some(checker_format);
        // The checker's compile language is a need only where the format's
        // provider declares that its checker compiles the source.
        let compiles = checker_format.is_some_and(|format| {
            match self.provider(Provided::CheckerFormat, format) {
                FleetProvider::Plugin(checker) => self
                    .governs(&checker)
                    .is_some_and(|g| g.checker_languages.iter().any(|l| l.format == format)),
                FleetProvider::Closed | FleetProvider::Unknown => false,
            }
        });
        Needs {
            contest_type,
            problem_type,
            checker_format,
            language,
            checker_language: checker_language.filter(|_| compiles),
        }
    }

    /// [`Self::needs`] of work of `contest_type` on `problem`, whose checker
    /// compiles its source in `checker_language`
    /// (`providers::checker_language_of`).
    pub fn needs_on<'a>(
        &self,
        contest_type: &'a str,
        problem: &'a crate::entity::problem::Model,
        language: Option<&'a str>,
        checker_language: Option<&'a str>,
    ) -> Needs<'a> {
        self.needs(
            contest_type,
            &problem.problem_type,
            &problem.checker_format,
            language,
            checker_language,
        )
    }

    /// Whether `local` has every key of `needs` loaded on its fleet-wide
    /// provider ([`Self::provider`]), or, for a key none ever recorded, on
    /// any plugin. `providers::runs_here` reads the same in SQL.
    pub fn all_loaded(&self, local: &crate::providers::Loaded, needs: Needs<'_>) -> bool {
        use crate::providers::FleetProvider;
        needs
            .each()
            .into_iter()
            .all(|(kind, key)| match self.provider(kind, key) {
                FleetProvider::Plugin(id) => local.has(kind, key, &id),
                FleetProvider::Unknown => local.has_key(kind, key),
                FleetProvider::Closed => false,
            })
    }

    // `providers::runnable` and `providers::provider` state these rules in
    // SQL over the rows they read (`plugin.is_enabled`, `plugin.governs`);
    // change them together.

    /// Why plugin `plugin_id`, known not to be loaded here, cannot serve,
    /// by the one fleet decision ([`Self::decision`]): the fleet disabled it;
    /// it is enabled and a ready replica serves its published version, to
    /// which the gateway sends the retry (`NotLoadedHere`); a replica, this
    /// one or a peer, is still applying its newest publish, or the fleet is
    /// not read yet, so a retry soon may serve (`Unavailable`); only replicas
    /// that are not ready serve it, so the gateway sends no browser there
    /// (`ServedUnready`); or no replica serves it, which is the fleet's
    /// state, not this replica's (`NotLoaded`). This is
    /// the one place they are told apart, so every answer about a plugin
    /// that is out (`AppError::from`) names the plugin unless a retry here
    /// may serve.
    pub fn outage(&self, plugin_id: &str) -> PluginOutage {
        let plugin_id = plugin_id.to_string();
        if !self.is_desired_enabled(&plugin_id) {
            return PluginOutage::Disabled { plugin_id };
        }
        if self.served_by_ready_peer(&plugin_id) {
            return PluginOutage::NotLoadedHere { plugin_id };
        }
        let Some(decision) = self.decision() else {
            return PluginOutage::Unavailable;
        };
        if self.settling_here(&plugin_id) || decision.settling(&plugin_id) {
            PluginOutage::Unavailable
        } else if decision.served(&plugin_id) {
            PluginOutage::ServedUnready { plugin_id }
        } else {
            PluginOutage::NotLoaded { plugin_id }
        }
    }

    pub(crate) fn set_desired(&self, plugin_id: &str, enabled: bool) {
        if let Ok(mut d) = self.desired.write() {
            d.insert(plugin_id.to_string(), enabled);
        }
    }

    /// The plugins enabled fleet-wide whose recorded hooks run for a
    /// `topic` event with `enabled_plugins`: every one with a global hook on
    /// it, and every one with a resource hook on it that the event's
    /// resource enables. A background event is complete once each has it
    /// delivered (`hooks::dispatch_hooks_once`).
    pub fn hook_plugins(
        &self,
        topic: &str,
        enabled_plugins: Option<&crate::hooks::ResourceEnablements>,
    ) -> std::collections::BTreeSet<String> {
        let desired = self.desired.read().map(|d| d.clone()).unwrap_or_default();
        let Ok(governs) = self.governs.read() else {
            return Default::default();
        };
        governs
            .iter()
            .filter(|(id, _)| desired.get(id.as_str()).copied().unwrap_or(false))
            .filter(|(id, g)| {
                g.hooks.iter().any(|hook| {
                    hook.topic == topic
                        && match hook.scope {
                            plugin_core::hook::HookScope::Global => true,
                            plugin_core::hook::HookScope::Resource => {
                                enabled_plugins.is_some_and(|e| e.contains_key(id.as_str()))
                            }
                        }
                })
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Every `kind` key a plugin of the fleet recorded providing, enabled or
    /// not: what work may name, whether or not a provider can run it now
    /// ([`Self::key_closure`] says why one cannot).
    pub fn recorded_keys(&self, kind: Provided) -> std::collections::HashSet<String> {
        self.governs
            .read()
            .map(|governs| {
                governs
                    .values()
                    .flat_map(|g| g.provides.keys(kind).iter().cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every plugin's recorded [`Governs`], in plugin id order.
    pub fn recorded_governs(&self) -> Vec<(String, Governs)> {
        let mut recorded: Vec<(String, Governs)> = self
            .governs
            .read()
            .map(|map| map.iter().map(|(id, g)| (id.clone(), g.clone())).collect())
            .unwrap_or_default();
        recorded.sort_by(|a, b| a.0.cmp(&b.0));
        recorded
    }

    /// Every plugin's display name per locale as the fleet recorded it
    /// (`plugin.names`), for naming a plugin no pack here names.
    pub fn recorded_names(&self) -> plugin_core::i18n::RecordedNames {
        let mut recorded = plugin_core::i18n::RecordedNames::default();
        if let Ok(names) = self.names.read() {
            for (plugin_id, by_locale) in names.iter() {
                for (locale, name) in by_locale {
                    recorded.insert(plugin_id, locale, name);
                }
            }
        }
        recorded
    }

    /// `plugin_id`'s recorded display names, if any.
    pub fn names_of(&self, plugin_id: &str) -> Option<std::collections::BTreeMap<String, String>> {
        self.names.read().ok()?.get(plugin_id).cloned()
    }

    /// Records `plugin_id`'s display names; whether they changed.
    pub(crate) fn set_names(
        &self,
        plugin_id: &str,
        names: std::collections::BTreeMap<String, String>,
    ) -> bool {
        self.names
            .write()
            .is_ok_and(|mut map| map.insert(plugin_id.to_string(), names.clone()) != Some(names))
    }

    pub(crate) fn set_governs(&self, plugin_id: &str, governs: Governs) {
        if let Ok(mut map) = self.governs.write() {
            map.insert(plugin_id.to_string(), governs);
        }
    }

    /// Drop everything recorded about a plugin the fleet no longer has.
    fn forget(&self, plugin_id: &str) {
        if let Ok(mut d) = self.desired.write() {
            d.remove(plugin_id);
        }
        if let Ok(mut g) = self.governs.write() {
            g.remove(plugin_id);
        }
        if let Ok(mut n) = self.names.write() {
            n.remove(plugin_id);
        }
    }
}

/// How this replica serves one plugin ([`PluginLifecycle::served_here`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServedHere {
    /// In the version the fleet published.
    Published,
    /// In an outdated or mismatched copy: it runs, but is not the plugin the
    /// fleet published, so what changes the plugin (a config write) is
    /// refused here.
    Outdated,
    /// Not at all, and why.
    Out(PluginOutage),
}

/// Why contests of `contest_type` cannot be served on this replica, if they
/// cannot: the type is closed fleet-wide ([`PluginLifecycle::key_closure`]:
/// every provider disabled, or its provider loaded on no live replica), or
/// the type's fleet-wide provider is not loaded here (`providers::resolve`).
/// Submissions to such a contest are refused and its results are
/// unavailable.
pub async fn contest_type_outage(state: &AppState, contest_type: &str) -> Option<PluginOutage> {
    if let Some(closed) = state
        .plugin_lifecycle
        .key_closure(Provided::ContestType, contest_type)
    {
        return Some(closed.into());
    }
    let resolved = crate::providers::resolve(
        &*state.registries.contest_type_registry.read().await,
        state
            .plugin_lifecycle
            .provider(Provided::ContestType, contest_type),
        Provided::ContestType,
        contest_type,
    );
    resolved.err().map(|unresolved| {
        unresolved
            .provider
            .map_or(PluginOutage::Unavailable, |plugin_id| {
                state.plugin_lifecycle.outage(&plugin_id)
            })
    })
}

/// How samples of `problem_type` are checked: as the registration here of
/// its fleet-wide evaluator declared. A type that evaluator has not
/// registered here, or that nothing evaluates, is `ServerOnly`, so a client
/// never checks locally what only the server can judge.
pub async fn sample_check(state: &AppState, problem_type: &str) -> SampleCheck {
    crate::providers::resolve(
        &*state.registries.evaluator_registry.read().await,
        state
            .plugin_lifecycle
            .provider(Provided::ProblemType, problem_type),
        Provided::ProblemType,
        problem_type,
    )
    .map_or(SampleCheck::ServerOnly, |evaluator| evaluator.samples)
}

/// The handler a new submission or code run with `needs` is accepted
/// through, or why none can take it now: the one acceptance rule of every
/// submit path, contest or practice. Work that would be parked is refused,
/// by the same rule (`PluginLifecycle::closed_by`): a contest type whose
/// providers are all disabled (`CONTEST_TYPE_DISABLED`), any other key whose
/// providers are (`PLUGIN_DISABLED`), or a key whose fleet-wide provider is
/// loaded on no live replica (`PLUGIN_NOT_LOADED`), each naming the plugin
/// and retried by the client. Otherwise the handler is the contest type's
/// fleet-wide provider (`providers::resolve`), the plugin that admits the
/// work through its `before_submission` hook. A replica that does not have
/// it loaded answers by the fleet decision ([`PluginLifecycle::outage`]):
/// `PLUGIN_NOT_LOADED_HERE` while a ready replica serves it, the fleet's
/// `PLUGIN_NOT_LOADED` while none does, and `CONTEST_TYPE_UNAVAILABLE` only
/// while this replica is still loading it; it never admits the work through
/// another provider.
pub async fn accepting_handler(
    state: &AppState,
    needs: Needs<'_>,
) -> Result<crate::registry::ContestTypeHandlers, AppError> {
    use broccoli_api_types::visibility::ClosedReason;
    let contest_type = needs.contest_type;
    match state.plugin_lifecycle.closed_by(needs) {
        Some(ClosedBy {
            plugin_id,
            provides: Provided::ContestType,
            reason: ClosedReason::Disabled,
        }) => {
            return Err(AppError::ContestTypeDisabled {
                contest_type: contest_type.to_string(),
                plugin_id,
            });
        }
        Some(ClosedBy {
            plugin_id,
            reason: ClosedReason::Disabled,
            ..
        }) => return Err(AppError::PluginDisabled(plugin_id)),
        Some(ClosedBy {
            plugin_id,
            reason: ClosedReason::NotLoaded,
            ..
        }) => return Err(AppError::PluginNotLoaded(plugin_id)),
        None => {}
    }
    crate::providers::resolve(
        &*state.registries.contest_type_registry.read().await,
        state
            .plugin_lifecycle
            .provider(Provided::ContestType, contest_type),
        Provided::ContestType,
        contest_type,
    )
    .map_err(|unresolved| {
        // Its provider is not loaded here: by name, by the one decision,
        // unless this replica is loading it, when a retry here may serve.
        match unresolved
            .provider
            .map(|plugin_id| state.plugin_lifecycle.outage(&plugin_id))
        {
            Some(PluginOutage::Unavailable) | None => {
                AppError::ContestTypeUnavailable(contest_type.to_string())
            }
            Some(outage) => outage.into(),
        }
    })
}

/// Plugins that are enabled in the desired state but not `Loaded` here,
/// sorted by id. In-memory only, so it is cheap enough for every health probe.
pub fn not_ready(state: &AppState) -> Vec<PluginNotReady> {
    let mut out = Vec::new();
    let Ok(registry) = state.plugins.get_registry().read() else {
        return vec![PluginNotReady {
            id: "*".into(),
            reason: "plugin registry lock poisoned".into(),
        }];
    };
    let outdated: HashMap<String, String> = match state.plugin_lifecycle.reported.lock() {
        Ok(reported) => reported
            .iter()
            .flat_map(|r| &r.report)
            .filter(|(_, p)| p.status == ReplicaPluginStatus::Outdated)
            .map(|(id, p)| (id.clone(), p.error.clone().unwrap_or_default()))
            .collect(),
        Err(_) => HashMap::new(),
    };
    for id in state.plugin_lifecycle.desired_enabled_ids() {
        let outdated = outdated.get(&id).cloned();
        let reason = match registry.get(&id).map(|e| &e.status) {
            Some(PluginStatus::Loaded) => match outdated {
                Some(error) => format!("still on the previous version: {error}"),
                None => continue,
            },
            Some(PluginStatus::Failed(error)) => error.clone(),
            Some(PluginStatus::Unloaded) => "not loaded yet".to_string(),
            None => "not installed on this replica".to_string(),
        };
        out.push(PluginNotReady { id, reason });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Boot: discover every plugin on disk, record new ones as enabled, and load
/// whatever the desired state says. Returns the plugins that failed to load
/// (they are retried by [`run`]). The plugins loaded may check configs
/// differently than the ones that last checked them, so once the server
/// listens it runs [`recheck_after_start`].
pub async fn boot(state: &AppState) -> anyhow::Result<Vec<PluginActivationFailure>> {
    state.plugins.discover_plugins()?;
    let ids: Vec<String> = state
        .plugins
        .list_plugins()?
        .into_iter()
        .map(|p| p.id)
        .collect();
    register_rows(&state.db, &registrations(state, &ids)).await?;
    record_declared(state, &ids).await?;
    let failures = with_applied(state, async |applied| {
        reconcile_locked(state, applied).await
    })
    .await?;
    crate::services::plugin_config::ref_stored_secrets(
        &state.db,
        state.plugins.get_registry(),
        None,
    )
    .await;
    Ok(failures)
}

/// Rechecks every problem's config issues with the plugins [`boot`] loaded
/// (see `services::config_issues`). It reads every problem a check reaches,
/// so a server runs it after it starts listening rather than holding its
/// port closed for as long as that takes.
pub async fn recheck_after_start(state: &AppState) {
    crate::services::config_issues::recheck_every_problem(
        &state.db,
        &crate::services::config_issues::ConfigChecker::of(state),
    )
    .await;
}

/// Converge this replica onto the desired state once.
pub async fn reconcile(state: &AppState) -> Result<Vec<PluginActivationFailure>, DbErr> {
    with_applied(state, async |applied| {
        reconcile_locked(state, applied).await
    })
    .await
}

/// Run `f` with this replica's applied state locked, then write the
/// replica's report. Every load and unload goes through here, so the report
/// the admin pages read can never lag a local change by more than one write.
async fn with_applied<T>(
    state: &AppState,
    f: impl AsyncFnOnce(&mut HashMap<String, Applied>) -> T,
) -> T {
    let mut applied = state.plugin_lifecycle.applied.lock().await;
    let out = f(&mut applied).await;
    write_report(state, &applied).await;
    out
}

/// What this replica reports for each plugin it knows (see
/// [`crate::plugin_fleet`]).
fn build_report(
    state: &AppState,
    applied: &HashMap<String, Applied>,
    now: Instant,
) -> ReplicaReport {
    let Ok(registry) = state.plugins.get_registry().read() else {
        return ReplicaReport::new();
    };
    let ids: std::collections::BTreeSet<&String> = applied.keys().chain(registry.keys()).collect();
    ids.into_iter()
        .map(|id| {
            let a = applied.get(id);
            let kept_previous = a.and_then(|a| a.kept_previous.clone());
            let (status, error) = match registry.get(id).map(|e| &e.status) {
                Some(PluginStatus::Loaded) if kept_previous.is_some() => {
                    (ReplicaPluginStatus::Outdated, kept_previous)
                }
                Some(PluginStatus::Loaded) if a.is_some_and(|a| a.mismatch.is_some()) => (
                    ReplicaPluginStatus::Mismatched,
                    a.and_then(|a| a.mismatch.clone()),
                ),
                Some(PluginStatus::Loaded) => (ReplicaPluginStatus::Loaded, None),
                Some(PluginStatus::Failed(e)) => (ReplicaPluginStatus::Failed, Some(e.clone())),
                None if a.is_some_and(|a| a.enabled) => (
                    ReplicaPluginStatus::NotInstalled,
                    a.and_then(|a| a.unavailable.clone()),
                ),
                _ => (ReplicaPluginStatus::Unloaded, None),
            };
            let retry_in_ms = a
                .and_then(|a| a.retry)
                .filter(|_| status != ReplicaPluginStatus::Loaded)
                .map(|r| r.at.saturating_duration_since(now).as_millis() as u64);
            let state = ReplicaPluginState {
                status,
                error,
                generation: a.map_or(0, |a| a.generation),
                retry_in_ms,
                version: a
                    .and_then(|a| a.fingerprint.as_ref())
                    .filter(|_| {
                        matches!(
                            status,
                            ReplicaPluginStatus::Loaded
                                | ReplicaPluginStatus::Outdated
                                | ReplicaPluginStatus::Mismatched
                        )
                    })
                    .map(|f| f.version.clone()),
            };
            (id.clone(), state)
        })
        .collect()
}

/// Record the report in memory, and write it if it changed. Best-effort: a
/// failed write only makes the admin view stale, and is retried on the next
/// pass. The row's heartbeat is [`heartbeat`]'s.
async fn write_report(state: &AppState, applied: &HashMap<String, Applied>) {
    let report = build_report(state, applied, Instant::now());
    let provides = crate::providers::Loaded::here(&state.registries).await;
    if !record_report(state, &report, &provides) {
        return;
    }
    match plugin_fleet::report(&state.db, &state.config.server.id, &report, &provides).await {
        Ok(()) => {
            // The plugins page shows this server's new state, and what it
            // can judge may have changed with it.
            use crate::services::live_events::topics;
            state.live.site_changed(topics::PLUGINS);
            state.live.site_changed(topics::REGISTRIES);
            if let Ok(mut reported) = state.plugin_lifecycle.reported.lock()
                && let Some(last) = reported.as_mut()
                && same_report(&last.report, &report)
            {
                last.written = true;
            }
        }
        Err(e) => tracing::warn!(error = %e, "Failed to write this replica's plugin report"),
    }
}

/// Keep `report` as this replica's latest, and say whether it is due to be
/// written: it changed, or no write of it has succeeded yet. Never due once
/// [`stop`] ran.
fn record_report(
    state: &AppState,
    report: &ReplicaReport,
    provides: &crate::providers::Loaded,
) -> bool {
    let Ok(mut reported) = state.plugin_lifecycle.reported.lock() else {
        return false;
    };
    let written = reported.as_ref().is_some_and(|last| {
        last.written && same_report(&last.report, report) && last.provides == *provides
    });
    *reported = Some(Reported {
        report: report.clone(),
        provides: provides.clone(),
        written,
    });
    !written
        && !state
            .plugin_lifecycle
            .stopped
            .load(std::sync::atomic::Ordering::SeqCst)
}

/// Reports are equal for write purposes when they differ at most in how long
/// is left until a retry: that shrinks on every call, and is only rewritten
/// along with a real change (a new attempt).
fn same_report(a: &ReplicaReport, b: &ReplicaReport) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((ka, va), (kb, vb))| {
            ka == kb
                && va.status == vb.status
                && va.error == vb.error
                && va.generation == vb.generation
                && va.version == vb.version
                && va.retry_in_ms.is_some() == vb.retry_in_ms.is_some()
        })
}

/// Stop writing this replica's report, for shutdown: once this returns, no
/// write is in progress and none will follow, so the row can be retired
/// without a reconcile tick re-creating it.
pub async fn stop(state: &AppState) {
    state
        .plugin_lifecycle
        .stopped
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // Every write happens under this lock (`with_applied`): taking it waits
    // out one already under way.
    drop(state.plugin_lifecycle.applied.lock().await);
}

/// This replica's heartbeat loop: touches its `plugin_replica` row every
/// [`plugin_fleet::HEARTBEAT_INTERVAL`] until [`stop`]. It never takes the
/// lifecycle's lock, so a long load or reload here does not make peers
/// treat this replica as dead and take the contest types it judges.
pub async fn heartbeat(state: AppState) {
    let mut interval = tokio::time::interval(plugin_fleet::HEARTBEAT_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        if state
            .plugin_lifecycle
            .stopped
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        if let Err(e) = plugin_fleet::heartbeat(&state.db, &state.config.server.id).await {
            tracing::warn!(error = %e, "Failed to touch this replica's heartbeat");
        }
    }
}

/// The per-replica reconcile loop. Runs until [`stop`].
pub async fn run(state: AppState) {
    let mut interval = tokio::time::interval(RECONCILE_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first tick fires immediately; boot has just reconciled.
    interval.tick().await;
    loop {
        interval.tick().await;
        if state
            .plugin_lifecycle
            .stopped
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        if let Err(e) = reconcile(&state).await {
            tracing::warn!(error = %e, "Plugin reconcile failed; retrying next tick");
        }
        // A bundle import restores problems no running server checked.
        crate::services::config_issues::recheck_marked(&state).await;
    }
}

async fn reconcile_locked(
    state: &AppState,
    applied: &mut HashMap<String, Applied>,
) -> Result<Vec<PluginActivationFailure>, DbErr> {
    let mut rows = plugin_entity::Entity::find().all(&state.db).await?;

    // A generation this replica has not applied means the fleet changed
    // (an admin action somewhere, or a peer recorded a new plugin): look for
    // plugin directories that appeared on this replica's disk since.
    let fleet_changed = rows.iter().any(|r| {
        applied
            .get(&r.id)
            .is_none_or(|a| a.generation != r.generation)
    });
    if fleet_changed && register_new_dirs(state).await? {
        rows = plugin_entity::Entity::find().all(&state.db).await?;
    }

    let now = Instant::now();
    let mut failures = Vec::new();
    // Rows deleted since the last pass: the fleet no longer has the plugin.
    let gone: Vec<String> = applied
        .keys()
        .filter(|id| !rows.iter().any(|r| &r.id == *id))
        .cloned()
        .collect();
    for id in &gone {
        forget(state, applied, id).await;
    }
    let published_archives = published_archives(&rows);
    let mut renamed = false;
    for row in rows {
        if let Some(governs) = row.governs.clone() {
            match serde_json::from_value::<Governs>(governs) {
                Ok(governs) => state.plugin_lifecycle.set_governs(&row.id, governs),
                // The table's shape check stores only rows this reads.
                Err(e) => tracing::error!(
                    plugin_id = %row.id,
                    host_error = %e,
                    "A plugin's recorded governs does not have the one shape both readers share"
                ),
            }
        }
        if let Some(names) = row.names.clone() {
            match serde_json::from_value(names) {
                Ok(names) => renamed |= state.plugin_lifecycle.set_names(&row.id, names),
                Err(e) => tracing::warn!(
                    plugin_id = %row.id,
                    host_error = %e,
                    "A plugin's recorded names are not a map of locales to names"
                ),
            }
        }
        let desired = Desired::of(&row);
        // Record the desired state BEFORE applying it: while an enabled
        // plugin is still loading here, the visibility kernel must already
        // treat it as enabled-but-not-loaded (fail closed), not as disabled.
        state.plugin_lifecycle.set_desired(&row.id, row.is_enabled);
        state
            .plugin_lifecycle
            .set_generation(&row.id, row.generation);
        let Some(id) = row_id(&row) else { continue };
        if let Err(error) = apply(state, applied, &id, desired, now).await {
            failures.push(PluginActivationFailure {
                plugin_id: row.id.clone(),
                error,
            });
        }
    }
    if fleet_changed || !gone.is_empty() {
        retain_cache(state, published_archives).await;
    }
    // A name another replica recorded names its plugin here too.
    if renamed {
        plugin_utils::update_translations(state).await;
    }
    // What the live replicas have loaded, this one's own registrations
    // included before its next report lands.
    let mut live = plugin_fleet::live_loaded(&state.db).await?;
    live.provides
        .merge(&crate::providers::Loaded::here(&state.registries).await);
    if let Ok(registry) = state.plugins.get_registry().read() {
        live.serving.extend(
            registry
                .iter()
                .filter(|(_, entry)| entry.status == PluginStatus::Loaded)
                .map(|(id, _)| id.clone()),
        );
    }
    state.plugin_lifecycle.set_fleet_loaded(live.provides);
    state.plugin_lifecycle.set_fleet_serving(live.serving);
    state.plugin_lifecycle.set_fleet_peers(FleetPeers {
        server_id: state.config.server.id.clone(),
        peers: live
            .replicas
            .into_iter()
            .filter(|r| r.server_id != state.config.server.id)
            .map(|r| (r.server_id, r.report))
            .collect(),
    });
    Ok(failures)
}

/// The row's plugin id, if it is a valid one. A row with an invalid id was
/// not written by this host; it is never applied, so its id never reaches a
/// path.
fn row_id(row: &plugin_entity::Model) -> Option<PluginId> {
    PluginId::parse(row.id.as_str())
        .inspect_err(|e| tracing::warn!(error = %e, "Ignoring a plugin row"))
        .ok()
}

/// The cache entries every published upload maps to.
fn published_archives(rows: &[plugin_entity::Model]) -> HashSet<String> {
    rows.iter()
        .filter_map(|r| plugin_distribution::cache_entry_for(r.archive_hash.as_deref()?))
        .collect()
}

/// Drop cached archives that are neither in `keep` (published) nor loaded
/// here: a version kept serving after a failed update is still loaded, so
/// its files stay until it is replaced.
async fn retain_cache(state: &AppState, mut keep: HashSet<String>) {
    if let Ok(registry) = state.plugins.get_registry().read() {
        keep.extend(
            registry
                .values()
                .filter_map(|e| plugin_distribution::cache_entry_of(state, &e.root_dir)),
        );
    }
    plugin_distribution::retain(state, keep).await;
}

/// Unload a plugin whose row was deleted and forget it on this replica. It
/// unloads through [`deactivate`], as every unload does, so its judging
/// sessions end and its SQL pool closes now; then this replica drops what it
/// recorded about it.
async fn forget(state: &AppState, applied: &mut HashMap<String, Applied>, plugin_id: &str) {
    if let Err(e) = deactivate(state, plugin_id).await {
        tracing::warn!(plugin_id, host_error = %e, "Could not unload a plugin the fleet forgot");
    }
    if let Ok(mut registry) = state.plugins.get_registry().write() {
        registry.remove(plugin_id);
    }
    applied.remove(plugin_id);
    state.plugin_lifecycle.forget(plugin_id);
    plugin_utils::update_translations(state).await;
    tracing::info!(plugin_id, "Plugin removed from the fleet; unloaded it here");
}

/// Locate the files `desired` publishes and fingerprint them. An uploaded
/// copy that does not match the published fingerprint is a damaged cache
/// entry (the archive itself was verified by hash when it was fetched), so
/// it is dropped and fetched once more.
async fn locate_published(
    state: &AppState,
    id: &PluginId,
    desired: &Desired,
) -> Result<(std::path::PathBuf, Option<Fingerprint>), PluginError> {
    let root = plugin_distribution::locate(state, id, &desired.source).await?;
    let local = plugin_utils::fingerprint(&root).await;
    let damaged = matches!(desired.source, PluginSource::Upload(_))
        && mismatch(desired.published.as_ref(), local.as_ref()).is_some();
    if !damaged {
        return Ok((root, local));
    }
    tracing::warn!(
        plugin_id = %id,
        "This server's copy of the uploaded plugin differs from the published one; fetching it again"
    );
    plugin_distribution::evict(state, &desired.source).await;
    let root = plugin_distribution::locate(state, id, &desired.source).await?;
    let local = plugin_utils::fingerprint(&root).await;
    Ok((root, local))
}

/// Bring one plugin to `desired` on this replica, honouring the retry backoff
/// of a previously failed load.
async fn apply(
    state: &AppState,
    applied: &mut HashMap<String, Applied>,
    id: &PluginId,
    desired: Desired,
    now: Instant,
) -> Result<(), PluginError> {
    let plugin_id = id.as_str();
    let loaded = state.plugins.is_plugin_loaded(plugin_id).unwrap_or(false);

    if !desired.enabled {
        if loaded {
            deactivate(state, plugin_id).await?;
        }
        let changed = applied
            .get(plugin_id)
            .is_none_or(|a| a.generation != desired.generation);
        if changed {
            // Keep the published version's manifest listed here while it is
            // off, so the admin pages describe what enabling would load.
            match plugin_distribution::locate(state, id, &desired.source).await {
                Ok(root) => plugin_utils::register_unloaded(state, plugin_id, &root),
                Err(e) => {
                    tracing::debug!(plugin_id, host_error = %e, "Disabled plugin's files are not available here");
                }
            }
        }
        applied.insert(
            plugin_id.to_string(),
            Applied {
                generation: desired.generation,
                enabled: false,
                retry: None,
                kept_previous: None,
                fingerprint: None,
                mismatch: None,
                unavailable: None,
            },
        );
        return Ok(());
    }

    let same = applied
        .get(plugin_id)
        .filter(|a| a.enabled && a.generation == desired.generation);
    let retry = same.and_then(|a| a.retry);
    match (same, retry) {
        (Some(_), None) if loaded => return Ok(()),
        (Some(_), Some(r)) if now < r.at => return Ok(()),
        _ => {}
    }

    let running = applied.get(plugin_id).and_then(|a| a.fingerprint.clone());
    // Never swap a running version for files that are not what the fleet
    // published: this replica's copy may be stale or half-synced. With
    // nothing running here, load them anyway and flag the difference, so a
    // fleet restarted onto new files without a Reload still serves.
    let (local, differs, result) = match locate_published(state, id, &desired).await {
        Err(error) => (
            None,
            None,
            Err(LoadFailure {
                error,
                kept_previous: loaded,
            }),
        ),
        Ok((root, local)) => {
            let differs = mismatch(desired.published.as_ref(), local.as_ref());
            let result = match &differs {
                Some(reason) if loaded => Err(LoadFailure {
                    error: PluginError::LoadFailed(reason.clone()),
                    kept_previous: true,
                }),
                _ => plugin_utils::load_from_dir(state, plugin_id, &root)
                    .await
                    .map(drop),
            };
            (local, differs, result)
        }
    };
    if result.is_ok() && differs.is_none() {
        record_governs(state, plugin_id, desired.generation).await;
    }
    let entry = match &result {
        Ok(()) => Applied {
            generation: desired.generation,
            enabled: true,
            retry: None,
            kept_previous: None,
            fingerprint: local,
            mismatch: differs,
            unavailable: None,
        },
        Err(failure) => {
            let r = Retry::after(retry, now);
            // Why it failed is the plugin's (its manifest, module or init).
            plugin_core::guest_log::about(
                plugin_id,
                "A plugin failed to load on this replica; it is retried",
                &format!(
                    "attempt {}, next in {}s, previous version kept: {}: {}",
                    r.attempts,
                    retry_delay(r.attempts).as_secs(),
                    failure.kept_previous,
                    failure.error
                ),
            );
            Applied {
                generation: desired.generation,
                enabled: true,
                retry: Some(r),
                kept_previous: failure.kept_previous.then(|| failure.error.to_string()),
                fingerprint: if failure.kept_previous { running } else { None },
                mismatch: None,
                unavailable: (!failure.kept_previous).then(|| failure.error.to_string()),
            }
        }
    };
    applied.insert(plugin_id.to_string(), entry);
    result.map_err(|f| f.error)
}

/// Unload a plugin for good (a disable, or the fleet forgot it). Its judging
/// sessions end now rather than as their results arrive: each ends as its
/// plugin being gone does (`fail_dispatch`), which hands the judgement back
/// while its type is parked. Every replica unloads through here, the one
/// that took the change and every one that applies it in its reconcile.
async fn deactivate(state: &AppState, plugin_id: &str) -> Result<(), PluginError> {
    purge_plugin_registrations(&state.registries, plugin_id).await;
    match state.plugins.unload_plugin(plugin_id) {
        // Never registered here: nothing of it runs, but its leftovers go.
        Ok(()) | Err(PluginError::NotFound(_)) => {}
        Err(e) => return Err(e),
    }
    let cut = state.registries.judging_sessions.cut(plugin_id);
    if cut > 0 {
        tracing::info!(
            plugin_id,
            sessions = cut,
            "Cut the judging sessions of an unloaded plugin"
        );
    }
    state.plugin_sql.forget(plugin_id).await;
    plugin_utils::update_translations(state).await;
    Ok(())
}

/// Record plugins found on this replica's disk that have no row yet, as
/// enabled (a newly installed plugin is on by default), each with the locale
/// it provides as a language pack (`plugins`: id and locale). A pack for a
/// locale another enabled plugin provides is recorded disabled instead,
/// since one enabled pack provides a locale, and logged; of two new packs for
/// one locale the one whose id sorts first is enabled.
///
/// Idempotent, so replicas booting together cannot fail on the primary key,
/// and in id order, so they cannot deadlock either: each insert locks its
/// rows in the order it lists them, and replicas that list the same rows in
/// one order wait for each other instead of each holding a row the other
/// wants.
async fn register_rows(
    db: &impl ConnectionTrait,
    plugins: &[(String, Option<String>)],
) -> Result<(), DbErr> {
    // A bundle directory whose name is not a valid id is never a plugin.
    let plugins: std::collections::BTreeMap<&String, &Option<String>> = plugins
        .iter()
        .filter(|(id, _)| {
            PluginId::parse(id.as_str())
                .inspect_err(|e| tracing::warn!(error = %e, "Ignoring a bundled plugin directory"))
                .is_ok()
        })
        .map(|(id, locale)| (id, locale))
        .collect();
    if plugins.is_empty() {
        return Ok(());
    }
    let insert = |enabled: bool, conflict: &str| {
        let rows: Vec<String> = (0..plugins.len())
            .map(|i| format!("(${}, {enabled}, 0, ${})", 2 * i + 1, 2 * i + 2))
            .collect();
        let values = plugins
            .iter()
            .flat_map(|(id, locale)| [id.as_str().into(), locale.as_deref().into()]);
        Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "INSERT INTO plugin (id, is_enabled, generation, host_locale) VALUES {} \
                 ON CONFLICT {conflict} DO NOTHING RETURNING id",
                rows.join(", ")
            ),
            values.collect::<Vec<sea_orm::Value>>(),
        )
    };
    // Enabled where nothing conflicts: neither the id nor, for a pack, the
    // locale an enabled plugin provides (the locale index).
    db.query_all_raw(insert(true, "")).await?;
    // What is still missing was kept out by a taken locale.
    for row in db.query_all_raw(insert(false, "(id)")).await? {
        let id: String = row.try_get("", "id")?;
        tracing::warn!(
            plugin_id = %id,
            locale = ?plugins.iter().find(|(p, _)| p.as_str() == id).and_then(|(_, l)| l.as_deref()),
            "Registered a language pack disabled: another enabled plugin provides its locale"
        );
    }
    Ok(())
}

/// What [`register_rows`] records for each of `ids` registered here: the id
/// and the locale its manifest provides as a language pack.
fn registrations(state: &AppState, ids: &[String]) -> Vec<(String, Option<String>)> {
    ids.iter()
        .map(|id| (id.clone(), registered_host_locale(state, id)))
        .collect()
}

/// Pick up plugin directories added to this replica's disk. Returns whether
/// any were found.
async fn register_new_dirs(state: &AppState) -> Result<bool, DbErr> {
    let new_ids = state.plugins.rediscover_plugins().unwrap_or_else(|e| {
        tracing::error!(error = %e, "Failed to rediscover plugins");
        Vec::new()
    });
    register_rows(&state.db, &registrations(state, &new_ids)).await?;
    record_declared(state, &new_ids).await?;
    Ok(!new_ids.is_empty())
}

/// The locale `plugin_id`'s manifest registered here provides as a
/// language pack.
fn registered_host_locale(state: &AppState, plugin_id: &str) -> Option<String> {
    state
        .plugins
        .get_registry()
        .read()
        .ok()?
        .get(plugin_id)?
        .manifest
        .host_locale()
        .map(str::to_string)
}

/// The display name per locale `plugin_id`'s own packs give it
/// (`plugin.<id>.name`), as registered here.
fn registered_names(
    state: &AppState,
    plugin_id: &str,
) -> std::collections::BTreeMap<String, String> {
    let key = format!("plugin.{plugin_id}.name");
    let Ok(registry) = state.plugins.get_registry().read() else {
        return Default::default();
    };
    registry
        .get(plugin_id)
        .map(|entry| {
            entry
                .translations
                .iter()
                .filter_map(|(locale, map)| Some((locale.clone(), map.get(&key)?.clone())))
                .collect()
        })
        .unwrap_or_default()
}

/// What the plugin loaded here governs.
async fn loaded_governs(state: &AppState, plugin_id: &str) -> Governs {
    let declared = state
        .plugins
        .get_registry()
        .read()
        .ok()
        .and_then(|r| r.get(plugin_id).map(|e| Declared::of(&e.manifest)))
        .unwrap_or_default();
    let mut unchecked_problem_types: Vec<String> = state
        .registries
        .evaluator_registry
        .read()
        .await
        .registered_by(plugin_id)
        .into_iter()
        .filter(|(_, evaluator)| !evaluator.uses_checker)
        .map(|(problem_type, _)| problem_type)
        .collect();
    unchecked_problem_types.sort();
    Governs {
        visibility: declared.visibility,
        provides: Provides::registered_by(&state.registries, plugin_id).await,
        unchecked_problem_types,
        hooks: declared.hooks,
        judging_inputs: declared.judging_inputs,
        checker_languages: declared.checker_languages,
        config_namespaces: declared.config_namespaces,
        outside_contest: declared.outside_contest,
        practice_contest_types: declared.practice_contest_types,
    }
}

/// What a plugin's manifest itself declares of what it governs, without
/// loading it: the parts of [`Governs`] that are not registrations.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
struct Declared {
    visibility: bool,
    hooks: Vec<HookTopic>,
    judging_inputs: Vec<String>,
    checker_languages: Vec<CheckerLanguage>,
    config_namespaces: Vec<DeclaredNamespace>,
    outside_contest: Vec<plugin_core::manifest::VisibilityKind>,
    practice_contest_types: Vec<String>,
}

impl Declared {
    fn of(manifest: &plugin_core::manifest::PluginManifest) -> Self {
        let mut practice_contest_types: Vec<String> = manifest
            .server
            .as_ref()
            .map(|server| server.practice_contest_types.clone())
            .unwrap_or_default();
        practice_contest_types.sort();
        practice_contest_types.dedup();
        Self {
            visibility: declares_visibility(manifest),
            hooks: declared_hooks(manifest),
            judging_inputs: declared_judging_inputs(manifest),
            checker_languages: declared_checker_languages(manifest),
            config_namespaces: declared_config_namespaces(manifest),
            outside_contest: declared_outside_contest(manifest),
            practice_contest_types,
        }
    }
}

/// Record, for each of `ids` registered here from a bundled copy, what its
/// manifest declares (`Declared`) in its recorded [`Governs`], keeping what
/// it provides: a plugin no replica ever loaded (a disabled one) and a row
/// an upgrade brought to the current shape know their hooks and judging
/// inputs from the manifest the fleet publishes, not only once a replica
/// loads it. Only where the fleet runs the bundled copy this replica has (no
/// upload, and the published content hash this copy's, or none published
/// yet), so a replica with another copy never records its manifest. In id
/// order, as [`register_rows`] writes.
async fn record_declared(state: &AppState, ids: &[String]) -> Result<(), DbErr> {
    let mut ids: Vec<&String> = ids.iter().collect();
    ids.sort();
    let empty = serde_json::to_value(Governs::default())
        .map_err(|e| DbErr::Custom(format!("the empty governs shape: {e}")))?;
    for id in ids {
        let Some((declared, root)) = state.plugins.get_registry().read().ok().and_then(|r| {
            r.get(id)
                .map(|e| (Declared::of(&e.manifest), e.root_dir.clone()))
        }) else {
            continue;
        };
        let Some(fingerprint) = plugin_utils::fingerprint(&root).await else {
            continue;
        };
        let declared = serde_json::to_value(&declared)
            .map_err(|e| DbErr::Custom(format!("a manifest's declared governs: {e}")))?;
        state
            .db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE plugin SET governs = COALESCE(governs, $2) || $3 \
                  WHERE id = $1 AND archive_hash IS NULL \
                    AND (content_hash IS NULL OR content_hash = $4) \
                    AND governs IS DISTINCT FROM COALESCE(governs, $2) || $3",
                [
                    id.as_str().into(),
                    empty.clone().into(),
                    declared.into(),
                    fingerprint.hash.into(),
                ],
            ))
            .await?;
    }
    Ok(())
}

/// Record what the published version of a plugin, just loaded here at
/// `generation`, governs and how its pack names it, if that changed: the
/// first load of a bundled
/// plugin, which no change published, records it this way. Fenced on the
/// generation, so a replica applying an older generation never overwrites
/// what a newer change published with it ([`publish`]). Best-effort: a
/// stale record only makes a peer that cannot load the plugin fail closed
/// for a slightly different scope.
async fn record_governs(state: &AppState, plugin_id: &str, generation: i64) {
    let governs = loaded_governs(state, plugin_id).await;
    let names = registered_names(state, plugin_id);
    if state.plugin_lifecycle.governs(plugin_id).as_ref() == Some(&governs)
        && state.plugin_lifecycle.names_of(plugin_id).as_ref() == Some(&names)
    {
        return;
    }
    let (Ok(value), Ok(names_value)) =
        (serde_json::to_value(&governs), serde_json::to_value(&names))
    else {
        return;
    };
    let result = state
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE plugin SET governs = $2, names = $4 \
              WHERE id = $1 AND generation = $3 \
                AND (governs IS DISTINCT FROM $2 OR names IS DISTINCT FROM $4)",
            [
                plugin_id.into(),
                value.into(),
                generation.into(),
                names_value.into(),
            ],
        ))
        .await;
    match result {
        Ok(done) if done.rows_affected() > 0 => {
            state.plugin_lifecycle.set_governs(plugin_id, governs);
            if state.plugin_lifecycle.set_names(plugin_id, names) {
                plugin_utils::update_translations(state).await;
            }
        }
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(plugin_id, host_error = %e, "Failed to record what a plugin governs")
        }
    }
}

/// Whether a manifest declares a visibility query.
pub fn declares_visibility(manifest: &plugin_core::manifest::PluginManifest) -> bool {
    manifest
        .server
        .as_ref()
        .is_some_and(|s| s.queries.iter().any(|q| q.topic == "visibility"))
}

/// A lifecycle change to record in the desired state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change<'a> {
    /// Enable (creating the row if needed). Refused if another replica
    /// published a different source meanwhile, so an enable never undoes an
    /// upload it did not load.
    Enable,
    /// Disable. Refused unless the plugin is enabled, checked in the same
    /// statement so it sees every replica's latest change. It changes only
    /// `is_enabled` and keeps whichever source is published, so it cannot
    /// undo another change.
    Disable,
    /// Re-apply an enabled plugin. Never enables: if another admin disabled
    /// the plugin meanwhile, the reload is refused instead of undoing that;
    /// likewise if the published source changed.
    Reload,
    /// Publish an uploaded archive as the plugin's source, and enable it.
    /// Carries what the uploader saw published when it checked the archive
    /// (`None`: no such plugin yet), and is refused if that changed since.
    Upload(Option<&'a PluginSource>),
    /// Remove the uploaded archive with this hash, so the bundled copy is
    /// the source again. Refused if a different upload was published since.
    RemoveUpload(&'a str),
}

/// Record `change` for one plugin and bump its generation, so every replica
/// re-applies it. Returns the new generation, or `None` when the change was
/// refused (see [`Change`]).
///
/// `loaded` is what the serving replica loaded from `source`: its
/// fingerprint becomes the version every other replica checks its own copy
/// against, and what it governs is recorded in the same statement, so the
/// record only ever describes a published version, and so is the locale
/// it provides as a language pack: a second enabled pack for a locale breaks
/// the plugin table's unique index, which [`locale_taken`] reads. `None` (a
/// disable, or publishing a source that is not loaded) keeps the recorded
/// ones.
async fn publish(
    db: &impl ConnectionTrait,
    plugin_id: &str,
    change: Change<'_>,
    loaded: Loaded<'_>,
    source: &PluginSource,
) -> Result<Option<i64>, DbErr> {
    let version = loaded.fingerprint.map(|f| f.version.clone());
    let hash = loaded.fingerprint.map(|f| f.hash.clone());
    let governs = loaded.governs.and_then(|g| serde_json::to_value(g).ok());
    let host_locale = loaded.host_locale.map(str::to_string);
    let names = loaded.names.and_then(|n| serde_json::to_value(n).ok());
    let archive = source.archive_hash().map(str::to_string);
    let statement = match change {
        Change::Enable => Statement::from_sql_and_values(
            DbBackend::Postgres,
            r#"INSERT INTO plugin (id, is_enabled, generation, updated_at, version, content_hash, archive_hash, governs, host_locale, names)
               VALUES ($1, TRUE, 1, NOW(), $2, $3, $4, $5, $6, $7)
               ON CONFLICT (id) DO UPDATE
                 SET is_enabled = TRUE,
                     generation = plugin.generation + 1,
                     updated_at = NOW(),
                     version = COALESCE(EXCLUDED.version, plugin.version),
                     content_hash = COALESCE(EXCLUDED.content_hash, plugin.content_hash),
                     governs = COALESCE(EXCLUDED.governs, plugin.governs),
                     host_locale = CASE WHEN EXCLUDED.governs IS NULL THEN plugin.host_locale
                                        ELSE EXCLUDED.host_locale END,
                     names = CASE WHEN EXCLUDED.governs IS NULL THEN plugin.names
                                  ELSE EXCLUDED.names END
                 WHERE plugin.archive_hash IS NOT DISTINCT FROM EXCLUDED.archive_hash
               RETURNING generation"#,
            [
                plugin_id.into(),
                version.into(),
                hash.into(),
                archive.into(),
                governs.into(),
                host_locale.into(),
                names.clone().into(),
            ],
        ),
        Change::Disable => Statement::from_sql_and_values(
            DbBackend::Postgres,
            r#"UPDATE plugin
                  SET is_enabled = FALSE, generation = generation + 1, updated_at = NOW()
               WHERE id = $1 AND is_enabled
               RETURNING generation"#,
            [plugin_id.into()],
        ),
        // Inserts only when the uploader expected a new plugin, updates only
        // when it expected exactly the source that is published. The
        // candidate row exists whenever a plugin row does, so the conflict
        // clause decides; without either, nothing is written.
        Change::Upload(replaces) => Statement::from_sql_and_values(
            DbBackend::Postgres,
            r#"INSERT INTO plugin (id, is_enabled, generation, updated_at, version, content_hash, archive_hash, governs, host_locale, names)
               SELECT $1, TRUE, 1, NOW(), $2, $3, $4, $7, $8, $9
                WHERE $5 OR EXISTS (SELECT 1 FROM plugin WHERE id = $1)
               ON CONFLICT (id) DO UPDATE
                 SET is_enabled = TRUE,
                     generation = plugin.generation + 1,
                     updated_at = NOW(),
                     version = COALESCE(EXCLUDED.version, plugin.version),
                     content_hash = COALESCE(EXCLUDED.content_hash, plugin.content_hash),
                     archive_hash = EXCLUDED.archive_hash,
                     governs = COALESCE(EXCLUDED.governs, plugin.governs),
                     host_locale = CASE WHEN EXCLUDED.governs IS NULL THEN plugin.host_locale
                                        ELSE EXCLUDED.host_locale END,
                     names = CASE WHEN EXCLUDED.governs IS NULL THEN plugin.names
                                  ELSE EXCLUDED.names END
                 WHERE NOT $5 AND plugin.archive_hash IS NOT DISTINCT FROM $6
               RETURNING generation"#,
            [
                plugin_id.into(),
                version.into(),
                hash.into(),
                archive.into(),
                replaces.is_none().into(),
                replaces
                    .and_then(PluginSource::archive_hash)
                    .map(str::to_string)
                    .into(),
                governs.into(),
                host_locale.into(),
                names.clone().into(),
            ],
        ),
        Change::Reload => Statement::from_sql_and_values(
            DbBackend::Postgres,
            r#"UPDATE plugin
                  SET generation = generation + 1, updated_at = NOW(),
                      version = COALESCE($2, version),
                      content_hash = COALESCE($3, content_hash),
                      governs = COALESCE($5, governs),
                      host_locale = CASE WHEN $5 IS NULL THEN host_locale ELSE $6 END,
                      names = CASE WHEN $5 IS NULL THEN names ELSE $7 END
               WHERE id = $1 AND is_enabled AND archive_hash IS NOT DISTINCT FROM $4
               RETURNING generation"#,
            [
                plugin_id.into(),
                version.into(),
                hash.into(),
                archive.into(),
                governs.into(),
                host_locale.into(),
                names.clone().into(),
            ],
        ),
        Change::RemoveUpload(removed) => Statement::from_sql_and_values(
            DbBackend::Postgres,
            r#"UPDATE plugin
                  SET generation = generation + 1, updated_at = NOW(), archive_hash = NULL,
                      version = COALESCE($2, version),
                      content_hash = COALESCE($3, content_hash),
                      governs = COALESCE($5, governs),
                      host_locale = CASE WHEN $5 IS NULL THEN host_locale ELSE $6 END,
                      names = CASE WHEN $5 IS NULL THEN names ELSE $7 END
               WHERE id = $1 AND archive_hash = $4
               RETURNING generation"#,
            [
                plugin_id.into(),
                version.into(),
                hash.into(),
                removed.into(),
                governs.into(),
                host_locale.into(),
                names.clone().into(),
            ],
        ),
    };
    match db.query_one_raw(statement).await? {
        Some(row) => Ok(Some(row.try_get("", "generation")?)),
        None => Ok(None),
    }
}

/// The unique index that keeps one enabled language pack per locale
/// (migration m0016).
const LOCALE_INDEX: &str = "plugin_one_enabled_per_host_locale";

/// Whether `err` is a write refused because another enabled plugin provides
/// its row's locale ([`LOCALE_INDEX`]).
fn breaks_locale_index(err: &DbErr) -> bool {
    match err {
        DbErr::Exec(sea_orm::RuntimeErr::SqlxError(e))
        | DbErr::Query(sea_orm::RuntimeErr::SqlxError(e)) => e
            .as_database_error()
            .and_then(|db| db.constraint())
            .is_some_and(|constraint| constraint == LOCALE_INDEX),
        _ => false,
    }
}

/// The enabled plugin other than `plugin_id` that provides `locale`'s host
/// text, if any.
pub(crate) async fn locale_taken(
    db: &impl ConnectionTrait,
    plugin_id: &str,
    locale: &str,
) -> Result<Option<String>, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM plugin WHERE is_enabled AND host_locale = $1 AND id <> $2",
            [locale.into(), plugin_id.into()],
        ))
        .await?;
    row.map(|row| row.try_get("", "id")).transpose()
}

/// What the serving replica loaded for a change it publishes.
#[derive(Debug, Clone, Copy, Default)]
struct Loaded<'a> {
    fingerprint: Option<&'a Fingerprint>,
    governs: Option<&'a Governs>,
    /// The locale its manifest provides as a language pack; recorded with
    /// `governs`.
    host_locale: Option<&'a str>,
    /// Its display name per locale ([`registered_names`]); recorded with
    /// `governs`.
    names: Option<&'a std::collections::BTreeMap<String, String>>,
}

/// Why a lifecycle change did not go through.
#[derive(Debug)]
enum ChangeError {
    /// The plugin could not be loaded on this replica, so nothing was
    /// published.
    Load(PluginError),
    /// Loaded here, but writing the desired state failed; this replica was
    /// returned to the old version.
    Db(DbErr),
    /// A reload of a plugin that is no longer enabled (disabled through
    /// another replica since this one last looked).
    NotEnabled(String),
    /// Another replica published a different source for the plugin since
    /// this one read it.
    Stale(String),
    /// An upload meant to add a new plugin, but a plugin with its id exists.
    AlreadyExists(String),
    /// A language pack for a locale another enabled pack provides.
    LanguagePackTaken { locale: String, by: String },
}

impl std::fmt::Display for ChangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChangeError::Load(e) => e.fmt(f),
            ChangeError::Db(e) => e.fmt(f),
            ChangeError::NotEnabled(id) => write!(f, "Plugin '{id}' is not enabled"),
            ChangeError::Stale(id) => write!(f, "Plugin '{id}' changed on another server"),
            ChangeError::AlreadyExists(id) => write!(f, "Plugin '{id}' already exists"),
            ChangeError::LanguagePackTaken { locale, by } => {
                write!(f, "The language pack '{by}' already provides '{locale}'")
            }
        }
    }
}

impl From<ChangeError> for AppError {
    fn from(e: ChangeError) -> Self {
        match e {
            ChangeError::Load(e) => e.into(),
            ChangeError::Db(e) => e.into(),
            ChangeError::NotEnabled(id) => {
                AppError::Conflict(format!("Plugin '{id}' is not enabled. Use enable instead."))
            }
            ChangeError::Stale(id) => AppError::Conflict(format!(
                "Plugin '{id}' was changed through another server meanwhile; refresh and try again"
            )),
            ChangeError::AlreadyExists(id) => AppError::PluginExists(id),
            ChangeError::LanguagePackTaken { locale, by } => AppError::LanguagePackTaken {
                locale,
                plugin_id: by,
            },
        }
    }
}

/// Load on this replica, then publish: the shared path behind enable,
/// reload, upload and removing an upload. A plugin that cannot load here is
/// not pushed to the fleet; the reconcile loop keeps retrying it locally
/// against the old desired state.
async fn load_then_publish(
    state: &AppState,
    applied: &mut HashMap<String, Applied>,
    id: &PluginId,
    change: Change<'_>,
    source: &PluginSource,
) -> Result<(), ChangeError> {
    let plugin_id = id.as_str();
    let before = Registered::now(state, plugin_id);
    let loaded = async {
        let root = plugin_distribution::locate(state, id, source)
            .await
            .map_err(|error| LoadFailure {
                error,
                kept_previous: false,
            })?;
        let previous = plugin_utils::load_from_dir(state, plugin_id, &root).await?;
        Ok::<_, LoadFailure>((root, previous))
    }
    .await;
    let (root, previous) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) => {
            if let Some(a) = applied.get_mut(plugin_id) {
                a.retry = Some(Retry::after(a.retry, Instant::now()));
            }
            if !failure.kept_previous {
                before.restore(state, plugin_id).await;
            }
            return Err(ChangeError::Load(failure.error));
        }
    };
    let fingerprint = plugin_utils::fingerprint(&root).await;
    let governs = loaded_governs(state, plugin_id).await;
    let host_locale = registered_host_locale(state, plugin_id);
    let names = registered_names(state, plugin_id);
    let loaded = Loaded {
        fingerprint: fingerprint.as_ref(),
        governs: Some(&governs),
        host_locale: host_locale.as_deref(),
        names: Some(&names),
    };
    let published = match publish(&state.db, plugin_id, change, loaded, source).await {
        Ok(Some(generation)) => Ok(generation),
        Ok(None) => Err(refused(state, plugin_id, change).await),
        Err(e) if breaks_locale_index(&e) => {
            let locale = host_locale.clone().unwrap_or_default();
            match locale_taken(&state.db, plugin_id, &locale).await {
                Ok(Some(by)) => Err(ChangeError::LanguagePackTaken { locale, by }),
                Ok(None) => Err(ChangeError::Stale(plugin_id.to_string())),
                Err(e) => Err(ChangeError::Db(e)),
            }
        }
        Err(e) => Err(ChangeError::Db(e)),
    };
    let generation = match published {
        Ok(generation) => generation,
        Err(e) => {
            // Not published, so the rest of the fleet stays on the old
            // version: so must this replica, or it alone runs the new code.
            match previous {
                Some(previous) => plugin_utils::roll_back(state, plugin_id, previous).await,
                None => {
                    if let Err(e) = deactivate(state, plugin_id).await {
                        tracing::warn!(plugin_id, host_error = %e, "Failed to unload an unpublished plugin");
                    }
                    before.restore(state, plugin_id).await;
                }
            }
            return Err(e);
        }
    };
    state.plugin_lifecycle.set_governs(plugin_id, governs);
    if state.plugin_lifecycle.set_names(plugin_id, names) {
        plugin_utils::update_translations(state).await;
    }
    applied.insert(
        plugin_id.to_string(),
        Applied {
            generation,
            enabled: true,
            retry: None,
            kept_previous: None,
            fingerprint,
            mismatch: None,
            unavailable: None,
        },
    );
    state.plugin_lifecycle.set_desired(plugin_id, true);
    Ok(())
}

/// Whether the fleet's desired state has `plugin_id` enabled.
async fn enabled_in_db(state: &AppState, plugin_id: &str) -> Result<bool, DbErr> {
    Ok(plugin_entity::Entity::find_by_id(plugin_id.to_string())
        .one(&state.db)
        .await?
        .is_some_and(|row| row.is_enabled))
}

/// What this replica had registered for a plugin that was not loaded, so a
/// change that publishes nothing can leave the registry as it found it
/// (a loaded plugin is put back by [`plugin_utils::roll_back`] instead).
enum Registered {
    /// Loaded, or registered from the directory a failed load used.
    Kept,
    /// Registered, unloaded, from this directory.
    Unloaded(std::path::PathBuf),
    /// Not registered at all.
    Absent,
}

impl Registered {
    fn now(state: &AppState, plugin_id: &str) -> Self {
        let Ok(registry) = state.plugins.get_registry().read() else {
            return Registered::Kept;
        };
        match registry.get(plugin_id) {
            None => Registered::Absent,
            Some(entry) if entry.status == PluginStatus::Loaded => Registered::Kept,
            Some(entry) => Registered::Unloaded(entry.root_dir.clone()),
        }
    }

    async fn restore(self, state: &AppState, plugin_id: &str) {
        match self {
            Registered::Kept => {}
            Registered::Unloaded(root) => plugin_utils::register_unloaded(state, plugin_id, &root),
            Registered::Absent => {
                purge_plugin_registrations(&state.registries, plugin_id).await;
                if let Ok(mut registry) = state.plugins.get_registry().write() {
                    registry.remove(plugin_id);
                }
            }
        }
    }
}

/// Why [`publish`] refused `change`.
async fn refused(state: &AppState, plugin_id: &str, change: Change<'_>) -> ChangeError {
    if change == Change::Reload {
        let enabled = plugin_entity::Entity::find_by_id(plugin_id)
            .one(&state.db)
            .await
            .ok()
            .flatten()
            .is_some_and(|row| row.is_enabled);
        if !enabled {
            return ChangeError::NotEnabled(plugin_id.to_string());
        }
    }
    // An upload of a new plugin is refused only when its row exists: the
    // statement inserts whenever none does.
    if change == Change::Upload(None) {
        return ChangeError::AlreadyExists(plugin_id.to_string());
    }
    ChangeError::Stale(plugin_id.to_string())
}

/// The source the fleet publishes for `plugin_id`: the row's, or this
/// replica's bundled copy for a plugin with no row yet.
async fn published_source(state: &AppState, id: &PluginId) -> Result<PluginSource, AppError> {
    let plugin_id = id.as_str();
    match plugin_entity::Entity::find_by_id(plugin_id)
        .one(&state.db)
        .await?
    {
        Some(row) => Ok(PluginSource::of(row.archive_hash.as_deref())),
        None if plugin_distribution::bundled_root(state, id).is_some() => Ok(PluginSource::Bundle),
        None => Err(AppError::NotFound(format!(
            "Plugin '{plugin_id}' not found"
        ))),
    }
}

/// A change to these plugins can change which config fields are secret and
/// what their config checks find, so it gives their stored secrets refs and
/// rechecks the problems those checks reach (see
/// [`crate::services::config_issues`]).
async fn recheck_config_issues(state: &AppState, plugin_ids: &[&str]) {
    crate::services::plugin_config::ref_stored_secrets(
        &state.db,
        state.plugins.get_registry(),
        Some(plugin_ids),
    )
    .await;
    crate::services::config_issues::recheck_problems_of_plugins(
        &state.db,
        &crate::services::config_issues::ConfigChecker::of(state),
        plugin_ids,
    )
    .await;
}

/// Enable a plugin fleet-wide.
///
/// Also the retry for a plugin that is enabled but failed on this replica.
pub async fn enable(state: &AppState, id: &PluginId) -> Result<(), AppError> {
    let plugin_id = id.as_str();
    let result = with_applied(state, async |applied| {
        let source = published_source(state, id).await?;
        // This replica may not have applied a peer's disable yet, so the
        // desired state comes from the database, not the local cache.
        if enabled_in_db(state, plugin_id).await?
            && state.plugins.is_plugin_loaded(plugin_id).unwrap_or(false)
        {
            return Err(AppError::Conflict(format!(
                "Plugin '{plugin_id}' is already enabled"
            )));
        }
        // Enabling is the fleet's state: a replica without the plugin's
        // files records it for the replicas that have them, which load it.
        if !plugin_distribution::loadable_here(state, id, &source) {
            return enable_elsewhere(state, plugin_id, &source).await;
        }
        Ok(load_then_publish(state, applied, id, Change::Enable, &source).await?)
    })
    .await;
    if result.is_ok() {
        recheck_config_issues(state, &[plugin_id]).await;
    }
    result
}

/// Enable `plugin_id`, whose `source` this replica cannot load, for the
/// fleet: the version, governs and locale it last recorded stand, and the
/// replicas that have its files load it.
async fn enable_elsewhere(
    state: &AppState,
    plugin_id: &str,
    source: &PluginSource,
) -> Result<(), AppError> {
    let published = publish(
        &state.db,
        plugin_id,
        Change::Enable,
        Loaded::default(),
        source,
    )
    .await;
    match published {
        Ok(Some(_)) => {
            state.plugin_lifecycle.set_desired(plugin_id, true);
            Ok(())
        }
        Ok(None) => Err(refused(state, plugin_id, Change::Enable).await.into()),
        Err(e) if breaks_locale_index(&e) => {
            let locale = plugin_entity::Entity::find_by_id(plugin_id)
                .one(&state.db)
                .await?
                .and_then(|row| row.host_locale)
                .unwrap_or_default();
            Err(match locale_taken(&state.db, plugin_id, &locale).await? {
                Some(by) => ChangeError::LanguagePackTaken { locale, by },
                None => ChangeError::Stale(plugin_id.to_string()),
            }
            .into())
        }
        Err(e) => Err(e.into()),
    }
}

/// Disable a plugin fleet-wide. Its pending timers are deleted: the plugin is
/// off everywhere, so they can never be delivered.
///
/// Keyed on the desired state, not on this replica's load state, so a plugin
/// that failed to load here can still be turned off.
pub async fn disable(state: &AppState, id: &PluginId) -> Result<(), AppError> {
    let plugin_id = id.as_str();
    let result = with_applied(state, async |applied| {
        let source = published_source(state, id).await?;
        let Some(generation) = publish(
            &state.db,
            plugin_id,
            Change::Disable,
            Loaded::default(),
            &source,
        )
        .await?
        else {
            return Err(AppError::Conflict(format!(
                "Plugin '{plugin_id}' is not currently enabled"
            )));
        };
        state.plugin_lifecycle.set_desired(plugin_id, false);
        let desired = Desired {
            enabled: false,
            generation,
            published: None,
            source,
        };
        apply(state, applied, id, desired, Instant::now()).await?;
        delete_timers(state, plugin_id).await;
        Ok(())
    })
    .await;
    if result.is_ok() {
        recheck_config_issues(state, &[plugin_id]).await;
    }
    result
}

/// Delete a plugin's pending timers once it is off or gone everywhere: they
/// can never be delivered. Best-effort.
async fn delete_timers(state: &AppState, plugin_id: &str) {
    if let Err(e) =
        crate::dispatcher::plugin_timer::delete_timers_for_plugin(&state.db, plugin_id).await
    {
        tracing::error!(
            plugin_id,
            host_error = %e,
            "Failed to delete pending timers for a plugin that is off"
        );
    }
}

/// Reload an enabled plugin from its published source, fleet-wide. This is
/// also the retry for a plugin that failed to load: it is accepted whatever
/// this replica's own load state, and a successful load here bumps the
/// generation, so every failing replica retries at once instead of waiting
/// out its backoff.
pub async fn reload(state: &AppState, id: &PluginId) -> Result<(), AppError> {
    let plugin_id = id.as_str();
    let result = with_applied(state, async |applied| {
        let source = published_source(state, id).await?;
        // Checked against the database so a peer's recent enable or disable
        // counts; `publish` re-checks atomically for a change in between.
        if !enabled_in_db(state, plugin_id).await? {
            return Err(ChangeError::NotEnabled(plugin_id.to_string()).into());
        }
        Ok(load_then_publish(state, applied, id, Change::Reload, &source).await?)
    })
    .await;
    if result.is_ok() {
        recheck_config_issues(state, &[plugin_id]).await;
    }
    result
}

/// Publish an uploaded plugin archive fleet-wide: store it in the blob
/// store, load it here, then record it as the plugin's source and enable it.
/// Every other replica fetches it from the blob store on its next poll.
///
/// `replaces` is the source the admin saw published when the archive was
/// checked (`None`: a new plugin). If another change landed since, nothing
/// is published and the upload is refused as a conflict. A load failure
/// here is returned as [`AppError::PluginLoadFailed`] and publishes nothing.
pub async fn install(
    state: &AppState,
    archive: PluginArchive,
    replaces: Option<PluginSource>,
) -> Result<(), AppError> {
    let stored = state.blob_store.put(archive.bytes()).await?;
    if stored != archive.hash() {
        return Err(AppError::Internal(format!(
            "blob store keyed the plugin archive {} as {stored}",
            archive.hash()
        )));
    }
    let id = archive.id().clone();
    let source = PluginSource::Upload(archive.hash().to_hex());
    let result = with_applied(state, async |applied| {
        // Unpack from the bytes in hand rather than fetching them back.
        let stored = plugin_distribution::store(state, archive).await;
        let result = match stored {
            Ok(_) => {
                let change = Change::Upload(replaces.as_ref());
                load_then_publish(state, applied, &id, change, &source).await
            }
            Err(e) => Err(ChangeError::Load(e)),
        };
        refresh_cache(state).await;
        result.map_err(|e| match e {
            ChangeError::Load(e) => AppError::PluginLoadFailed(e.to_string()),
            other => other.into(),
        })
    })
    .await;
    if result.is_ok() {
        recheck_config_issues(state, &[id.as_str()]).await;
    }
    result
}

/// [`retain_cache`] against the rows as they are now.
async fn refresh_cache(state: &AppState) {
    match plugin_entity::Entity::find().all(&state.db).await {
        Ok(rows) => retain_cache(state, published_archives(&rows)).await,
        Err(e) => tracing::warn!(error = %e, "Skipped plugin cache cleanup"),
    }
}

/// What removing a plugin's upload does.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum UploadRemoval {
    /// The bundled copy is the plugin's source again.
    BundleRestored,
    /// No bundled copy exists, so the plugin is gone from the fleet.
    Removed,
}

/// Remove a plugin's uploaded version fleet-wide. With a bundled copy on
/// this replica, that copy becomes the source again (loaded here first if
/// the plugin is enabled); without one, the plugin's row is deleted, which
/// unloads it on every replica, and its pending timers go with it.
///
/// `expect` is the outcome the admin confirmed. Which one happens depends on
/// this replica's bundle, so if it differs nothing is changed and the call
/// is refused as a conflict.
pub async fn remove_upload(
    state: &AppState,
    id: &PluginId,
    expect: UploadRemoval,
) -> Result<UploadRemoval, AppError> {
    let plugin_id = id.as_str();
    let result = with_applied(state, async |applied| {
        let row = plugin_entity::Entity::find_by_id(plugin_id)
            .one(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Plugin '{plugin_id}' not found")))?;
        let Some(archive) = row.archive_hash.clone() else {
            return Err(AppError::Conflict(format!(
                "Plugin '{plugin_id}' has no uploaded version"
            )));
        };
        let bundled = plugin_distribution::bundled_root(state, id);
        let would = match bundled {
            Some(_) => UploadRemoval::BundleRestored,
            None => UploadRemoval::Removed,
        };
        if would != expect {
            return Err(AppError::Conflict(match would {
                UploadRemoval::BundleRestored => format!(
                    "This server has a bundled copy of '{plugin_id}', so removing the upload \
                     would restore it rather than remove the plugin; confirm again"
                ),
                UploadRemoval::Removed => format!(
                    "This server has no bundled copy of '{plugin_id}', so removing the upload \
                     would remove the plugin from every server; confirm again"
                ),
            }));
        }
        let change = Change::RemoveUpload(&archive);
        let stale = || ChangeError::Stale(plugin_id.to_string());
        let outcome = match bundled {
            Some(_) if row.is_enabled => {
                load_then_publish(state, applied, id, change, &PluginSource::Bundle).await?;
                UploadRemoval::BundleRestored
            }
            Some(root) => {
                let fingerprint = plugin_utils::fingerprint(&root).await;
                let loaded = Loaded {
                    fingerprint: fingerprint.as_ref(),
                    governs: None,
                    host_locale: None,
                    names: None,
                };
                let generation = publish(&state.db, plugin_id, change, loaded, &PluginSource::Bundle)
                .await?
                .ok_or_else(stale)?;
                let desired = Desired {
                    enabled: false,
                    generation,
                    published: fingerprint,
                    source: PluginSource::Bundle,
                };
                apply(state, applied, id, desired, Instant::now()).await?;
                UploadRemoval::BundleRestored
            }
            None => {
                let deleted = state
                    .db
                    .execute_raw(Statement::from_sql_and_values(
                        DbBackend::Postgres,
                        "DELETE FROM plugin WHERE id = $1 AND archive_hash = $2",
                        [plugin_id.into(), archive.clone().into()],
                    ))
                    .await?;
                if deleted.rows_affected() == 0 {
                    return Err(stale().into());
                }
                forget(state, applied, plugin_id).await;
                delete_timers(state, plugin_id).await;
                if let Err(e) = crate::plugin_db::schema::retire(&state.db, plugin_id).await {
                    tracing::warn!(plugin_id, host_error = %e, "Could not retire the plugin's database role");
                }
                UploadRemoval::Removed
            }
        };
        refresh_cache(state).await;
        Ok(outcome)
    })
    .await;
    if result.is_ok() {
        recheck_config_issues(state, &[plugin_id]).await;
    }
    result
}

/// Reload every enabled plugin (including ones that failed to load here)
/// and pick up new plugin directories in the bundle, fleet-wide.
pub async fn reload_all(state: &AppState) -> Result<ReloadAllResponse, AppError> {
    let result = with_applied(state, async |applied| {
        let rows = plugin_entity::Entity::find().all(&state.db).await?;
        let enabled: Vec<(PluginId, PluginSource)> = rows
            .iter()
            // The fleet's desired state, not this replica's cache of it, so a
            // peer's recent enable or disable counts.
            .filter(|r| r.is_enabled)
            .filter_map(|r| Some((row_id(r)?, PluginSource::of(r.archive_hash.as_deref()))))
            .collect();

        let mut reloaded = Vec::new();
        let mut failed = Vec::new();
        for (id, source) in enabled {
            match load_then_publish(state, applied, &id, Change::Reload, &source).await {
                Ok(()) => reloaded.push(id.to_string()),
                Err(e) => {
                    plugin_core::guest_log::about(&id, "A plugin failed to reload", &e.to_string());
                    failed.push(ReloadFailure {
                        id: id.to_string(),
                        error: e.to_string(),
                    });
                }
            }
        }

        let new_ids = state.plugins.rediscover_plugins().unwrap_or_else(|e| {
            tracing::error!("Failed to rediscover plugins: {}", e);
            Vec::new()
        });
        register_rows(&state.db, &registrations(state, &new_ids)).await?;
        // A new row starts enabled unless an operator already recorded it as
        // disabled; apply whatever the table says.
        let rows = plugin_entity::Entity::find().all(&state.db).await?;
        let now = Instant::now();
        for row in rows.into_iter().filter(|r| new_ids.contains(&r.id)) {
            let Some(id) = row_id(&row) else { continue };
            let desired = Desired::of(&row);
            if let Err(e) = apply(state, applied, &id, desired, now).await {
                plugin_core::guest_log::about(
                    &row.id,
                    "A new plugin failed to load",
                    &e.to_string(),
                );
                failed.push(ReloadFailure {
                    id: row.id.clone(),
                    error: e.to_string(),
                });
            }
            state.plugin_lifecycle.set_desired(&row.id, row.is_enabled);
        }

        Ok(ReloadAllResponse {
            reloaded,
            new: new_ids,
            failed,
        })
    })
    .await;
    if let Ok(response) = &result {
        let ids: Vec<&str> = response
            .reloaded
            .iter()
            .chain(&response.new)
            .map(String::as_str)
            .collect();
        recheck_config_issues(state, &ids).await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One enabled pack provides a locale: a new pack for a locale an enabled
    /// plugin provides is registered disabled, and of two new packs for one
    /// locale only one is enabled, whatever order they are listed in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_language_pack_for_a_taken_locale_is_registered_disabled() {
        let (_container, db) = migrated_database().await;
        let pack = |id: &str, locale: &str| (id.to_string(), Some(locale.to_string()));
        register_rows(
            &db,
            &[
                pack("en-b", "en"),
                ("other".to_string(), None),
                pack("en-a", "en"),
            ],
        )
        .await
        .expect("register");
        register_rows(&db, &[pack("en-c", "en"), pack("zh", "zh-CN")])
            .await
            .expect("register again");
        let mut rows: Vec<(String, bool)> = plugin_entity::Entity::find()
            .all(&db)
            .await
            .expect("rows")
            .into_iter()
            .map(|row| (row.id, row.is_enabled))
            .collect();
        rows.sort();
        assert_eq!(
            rows,
            [
                ("en-a".to_string(), true),
                ("en-b".to_string(), false),
                ("en-c".to_string(), false),
                ("other".to_string(), true),
                ("zh".to_string(), true),
            ]
        );
    }

    /// `plugin.governs` has the one shape [`Governs`] reads: a row missing a
    /// field or carrying another is refused when it is written, so the SQL
    /// that reads the column and the struct never read a row differently.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn governs_is_stored_only_in_the_shape_both_readers_share() {
        let (_container, db) = migrated_database().await;
        let write = |governs: serde_json::Value| {
            db.execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO plugin (id, is_enabled, generation, governs) VALUES ('p', TRUE, 0, $1) \
                 ON CONFLICT (id) DO UPDATE SET governs = EXCLUDED.governs",
                [governs.into()],
            ))
        };
        for partial in [
            serde_json::json!({"visibility": false, "contest_types": ["x"]}),
            serde_json::json!({
                "visibility": false, "contest_types": [], "problem_types": [], "checker_formats": [],
                "languages": [], "unchecked_problem_types": [], "hooks": [], "judging_inputs": [], "checker_languages": [], "practice_contest_types": [], "config_namespaces": [], "outside_contest": [], "host_locale": null,
            }),
            serde_json::json!({
                "visibility": "no", "contest_types": [], "problem_types": [], "checker_formats": [],
                "languages": [], "unchecked_problem_types": [], "hooks": [], "judging_inputs": [], "checker_languages": [],
            "practice_contest_types": [], "config_namespaces": [],
            "outside_contest": [],
            }),
            serde_json::json!([]),
        ] {
            assert!(
                write(partial.clone()).await.is_err(),
                "{partial} was stored"
            );
        }
        let whole = Governs {
            visibility: true,
            provides: Provides {
                contest_types: vec!["x".into()],
                problem_types: vec!["batch".into(), "communication".into()],
                checker_formats: vec!["lines".into()],
                languages: vec!["cpp".into()],
            },
            unchecked_problem_types: vec!["communication".into()],
            hooks: vec![crate::plugin_lifecycle::HookTopic {
                topic: "after_submission".into(),
                scope: plugin_core::hook::HookScope::Global,
            }],
            judging_inputs: vec!["checker".into()],
            checker_languages: vec![],
            config_namespaces: vec![DeclaredNamespace {
                namespace: "x".into(),
                scopes: vec!["problem".into()],
            }],
            outside_contest: vec![plugin_core::manifest::VisibilityKind::Problem],
            practice_contest_types: vec!["t".into()],
        };
        write(serde_json::to_value(&whole).unwrap())
            .await
            .expect("the whole shape is stored");
        let stored = plugin_entity::Entity::find_by_id("p")
            .one(&db)
            .await
            .expect("row")
            .and_then(|row| row.governs)
            .expect("governs");
        assert_eq!(serde_json::from_value::<Governs>(stored).unwrap(), whole);
    }

    /// A migrated database in a container of its own.
    async fn migrated_database() -> (
        testcontainers::ContainerAsync<testcontainers_modules::postgres::Postgres>,
        common::db::DatabaseConnection,
    ) {
        use testcontainers::runners::AsyncRunner;

        let container = common::test_util::postgres_image()
            .start()
            .await
            .expect("start postgres");
        let port = container.get_host_port_ipv4(5432).await.expect("port");
        let url = format!("postgres://postgres:postgres@127.0.0.1:{port}/postgres");
        crate::database::BootSession::acquire(
            &url,
            &crate::database::app_session(&crate::config::DatabaseConfig::default()),
        )
        .await
        .expect("boot session")
        .migrate()
        .await
        .expect("migrate");
        let db = sea_orm::Database::connect(&url)
            .await
            .expect("connect")
            .into();
        (container, db)
    }

    /// A lifecycle where `judge` provides contest type `t`, `eval` the
    /// evaluator of problem type `p` and `check` the checker of format `c`,
    /// enabled as given.
    fn providers(judge_enabled: bool, eval_enabled: bool, check_enabled: bool) -> PluginLifecycle {
        let lifecycle = PluginLifecycle::default();
        let provides = |provides: Provides| Governs {
            provides,
            ..Governs::default()
        };
        lifecycle.set_governs(
            "judge",
            provides(Provides {
                contest_types: vec!["t".into()],
                ..Provides::default()
            }),
        );
        lifecycle.set_governs(
            "eval",
            provides(Provides {
                problem_types: vec!["p".into()],
                ..Provides::default()
            }),
        );
        lifecycle.set_governs(
            "check",
            provides(Provides {
                checker_formats: vec!["c".into()],
                ..Provides::default()
            }),
        );
        lifecycle.set_desired("judge", judge_enabled);
        lifecycle.set_desired("eval", eval_enabled);
        lifecycle.set_desired("check", check_enabled);
        lifecycle
    }

    fn state(status: ReplicaPluginStatus) -> ReplicaPluginState {
        ReplicaPluginState {
            status,
            error: None,
            generation: 1,
            retry_in_ms: None,
            version: None,
        }
    }

    /// This replica's readiness and admission read one decision: lacking a
    /// plugin a ready peer serves, it is not ready and refuses that plugin
    /// as missing here; lacking one only an unready peer serves, it answers
    /// the fleet's state, since the gateway cannot send the request there.
    #[test]
    fn readiness_and_admission_read_one_decision() {
        let lifecycle = PluginLifecycle::reporting(
            [
                ("a".to_string(), state(ReplicaPluginStatus::Loaded)),
                ("b".to_string(), state(ReplicaPluginStatus::NotInstalled)),
            ]
            .into(),
        );
        for plugin in ["a", "b"] {
            lifecycle.set_desired(plugin, true);
            lifecycle.set_generation(plugin, 1);
        }
        assert!(lifecycle.ready(), "no fleet read yet");
        assert_eq!(lifecycle.outage("b"), PluginOutage::Unavailable);

        // A peer serves both: it is ready, and this replica sends b there.
        let peer = |id: &str, entries: &[(&str, ReplicaPluginStatus)]| {
            (
                id.to_string(),
                entries
                    .iter()
                    .map(|(p, s)| (p.to_string(), state(*s)))
                    .collect::<ReplicaReport>(),
            )
        };
        lifecycle.set_fleet_peers(FleetPeers {
            server_id: "here".into(),
            peers: vec![peer(
                "there",
                &[
                    ("a", ReplicaPluginStatus::Loaded),
                    ("b", ReplicaPluginStatus::Loaded),
                ],
            )],
        });
        assert!(!lifecycle.ready());
        assert_eq!(lifecycle.missing_here(), ["b".to_string()].into());
        assert_eq!(
            lifecycle.outage("b"),
            PluginOutage::NotLoadedHere {
                plugin_id: "b".into()
            }
        );

        // A peer serves only b: each lacks the other's, and the tie-break
        // keeps "here" ("here" < "there") ready, so b is refused as served
        // only by a server that is not ready, not as routed elsewhere.
        lifecycle.set_fleet_peers(FleetPeers {
            server_id: "here".into(),
            peers: vec![peer(
                "there",
                &[
                    ("a", ReplicaPluginStatus::NotInstalled),
                    ("b", ReplicaPluginStatus::Loaded),
                ],
            )],
        });
        assert!(lifecycle.ready());
        assert_eq!(
            lifecycle.outage("b"),
            PluginOutage::ServedUnready {
                plugin_id: "b".into()
            }
        );
        assert!(lifecycle.decision().unwrap().mixed());

        // A disabled plugin counts for nothing.
        lifecycle.set_desired("b", false);
        assert!(lifecycle.ready());
        assert!(lifecycle.missing_here().is_empty());
        assert_eq!(
            lifecycle.outage("b"),
            PluginOutage::Disabled {
                plugin_id: "b".into()
            }
        );
    }

    /// How this replica serves a plugin, for every path that needs one: its
    /// published version, an outdated copy, or why not.
    #[test]
    fn a_plugin_is_served_here_published_outdated_or_out() {
        let lifecycle = PluginLifecycle::reporting(
            [
                ("p".to_string(), state(ReplicaPluginStatus::Loaded)),
                ("q".to_string(), state(ReplicaPluginStatus::Outdated)),
                ("r".to_string(), state(ReplicaPluginStatus::Failed)),
            ]
            .into(),
        );
        for plugin in ["p", "q", "r"] {
            lifecycle.set_desired(plugin, true);
            lifecycle.set_generation(plugin, 1);
        }
        lifecycle.set_fleet_peers(FleetPeers {
            server_id: "here".into(),
            peers: vec![],
        });
        assert_eq!(lifecycle.served_here("p"), ServedHere::Published);
        assert_eq!(lifecycle.served_here("q"), ServedHere::Outdated);
        assert_eq!(
            lifecycle.served_here("r"),
            ServedHere::Out(PluginOutage::NotLoaded {
                plugin_id: "r".into()
            })
        );
        lifecycle.set_desired("p", false);
        assert_eq!(
            lifecycle.served_here("p"),
            ServedHere::Out(PluginOutage::Disabled {
                plugin_id: "p".into()
            })
        );
    }

    /// A problem's submit is closed for each language whose providers are
    /// all disabled, and closed outright, by the first of them, once no
    /// recorded language is left open; what it needs besides a language
    /// closes it first.
    #[test]
    fn a_problem_is_closed_per_language_and_outright_once_no_language_is_open() {
        use broccoli_api_types::visibility::ClosedLanguage;
        let lifecycle = providers(true, true, true);
        let languages = |languages: &[&str]| Governs {
            provides: Provides {
                languages: languages.iter().map(|l| l.to_string()).collect(),
                ..Provides::default()
            },
            ..Governs::default()
        };
        lifecycle.set_governs("langs-a", languages(&["cpp", "python3"]));
        lifecycle.set_governs("langs-b", languages(&["java"]));
        lifecycle.set_desired("langs-a", false);
        lifecycle.set_desired("langs-b", true);
        let needs = lifecycle.needs("t", "p", "c", None, None);
        let closed = |language: &str, plugin_id: &str| ClosedLanguage {
            language: language.into(),
            closed_by: ClosedBy {
                plugin_id: plugin_id.into(),
                provides: Provided::Language,
                reason: broccoli_api_types::visibility::ClosedReason::Disabled,
            },
        };

        let some = lifecycle.problem_closure(needs, None);
        assert_eq!(some.closed_by, None);
        assert_eq!(
            some.closed_languages,
            vec![closed("cpp", "langs-a"), closed("python3", "langs-a")]
        );

        lifecycle.set_desired("langs-b", false);
        let all = lifecycle.problem_closure(needs, None);
        assert_eq!(
            all.closed_by,
            Some(ClosedBy {
                plugin_id: "langs-a".into(),
                provides: Provided::Language,
                reason: broccoli_api_types::visibility::ClosedReason::Disabled,
            })
        );
        assert_eq!(all.closed_languages.len(), 3);

        // A problem that names its languages is closed by those alone.
        lifecycle.set_desired("langs-b", true);
        let java_only = HashSet::from(["java"]);
        let named = lifecycle.problem_closure(needs, Some(&java_only));
        assert_eq!((named.closed_by, named.closed_languages), (None, vec![]));
        let cpp_only = HashSet::from(["cpp"]);
        assert_eq!(
            lifecycle.problem_closure(needs, Some(&cpp_only)).closed_by,
            Some(ClosedBy {
                plugin_id: "langs-a".into(),
                provides: Provided::Language,
                reason: broccoli_api_types::visibility::ClosedReason::Disabled,
            })
        );

        // The contest type closes it before any language does.
        lifecycle.set_desired("judge", false);
        assert_eq!(
            lifecycle.problem_closure(needs, None).closed_by,
            Some(ClosedBy {
                plugin_id: "judge".into(),
                provides: Provided::ContestType,
                reason: broccoli_api_types::visibility::ClosedReason::Disabled,
            })
        );
    }

    /// A plugin is out as loaded nowhere only while no live replica serves
    /// it and none is still applying its newest publish: just after an
    /// enable, while the fleet read predates it, a retry soon may serve, so
    /// the answer is the short `Unavailable`, never loaded nowhere.
    #[test]
    fn a_plugin_is_loaded_nowhere_only_once_the_fleet_has_applied_its_publish() {
        let lifecycle = PluginLifecycle::reporting(
            [("p".to_string(), state(ReplicaPluginStatus::NotInstalled))].into(),
        );
        lifecycle.set_desired("p", true);
        lifecycle.set_generation("p", 1);
        // Before the fleet is read nothing is out as loaded nowhere.
        assert_eq!(lifecycle.outage("p"), PluginOutage::Unavailable);
        let peer = |generation: i64, status: ReplicaPluginStatus| FleetPeers {
            server_id: "here".into(),
            peers: vec![(
                "there".into(),
                [(
                    "p".to_string(),
                    ReplicaPluginState {
                        generation,
                        ..state(status)
                    },
                )]
                .into(),
            )],
        };
        // The enable is newer than the peer's last report, and the fleet's
        // serving snapshot lacks p: the peer is still applying it.
        lifecycle.set_fleet_serving(["q".to_string()].into());
        lifecycle.set_fleet_peers(peer(0, ReplicaPluginStatus::NotInstalled));
        assert_eq!(lifecycle.outage("p"), PluginOutage::Unavailable);
        // The peer has applied it and serves it: this replica sends it there.
        lifecycle.set_fleet_peers(peer(1, ReplicaPluginStatus::Loaded));
        assert_eq!(
            lifecycle.outage("p"),
            PluginOutage::NotLoadedHere {
                plugin_id: "p".into()
            }
        );
        // The peer has applied it and failed: no server serves it.
        lifecycle.set_fleet_peers(peer(1, ReplicaPluginStatus::Failed));
        assert_eq!(
            lifecycle.outage("p"),
            PluginOutage::NotLoaded {
                plugin_id: "p".into()
            }
        );
        lifecycle.set_desired("p", false);
        assert_eq!(
            lifecycle.outage("p"),
            PluginOutage::Disabled {
                plugin_id: "p".into()
            }
        );
    }

    /// A contest type judges practice exactly when its fleet-wide provider
    /// declares it: another plugin's declaration for the same type does not
    /// count while that plugin is not the provider, every provider disabled
    /// goes by what the recording plugins declare, and a type no plugin
    /// records is not refused.
    #[test]
    fn a_contest_type_judges_practice_by_its_fleet_providers_declaration() {
        let lifecycle = PluginLifecycle::default();
        let governs = |practice: bool| Governs {
            provides: Provides {
                contest_types: vec!["t".into()],
                ..Provides::default()
            },
            practice_contest_types: if practice { vec!["t".into()] } else { vec![] },
            ..Governs::default()
        };
        lifecycle.set_governs("a-contest", governs(false));
        lifecycle.set_governs("b-contest", governs(true));
        lifecycle.set_desired("a-contest", true);
        lifecycle.set_desired("b-contest", true);
        assert!(!lifecycle.judges_practice("t"), "the provider sorts first");
        lifecycle.set_desired("a-contest", false);
        assert!(
            lifecycle.judges_practice("t"),
            "the next provider declares it"
        );
        lifecycle.set_desired("b-contest", false);
        assert!(
            lifecycle.judges_practice("t"),
            "closed: a recording plugin declares it"
        );
        assert!(lifecycle.judges_practice("unknown"));
    }

    /// A language whose fleet-wide provider is enabled but loaded on no live
    /// replica closes the problem's submit for it as a disabled one does,
    /// naming that provider as not loaded: one closure rule for each key.
    #[test]
    fn a_language_whose_provider_is_loaded_nowhere_is_closed_by_it() {
        use broccoli_api_types::visibility::{ClosedLanguage, ClosedReason};
        let lifecycle = providers(true, true, true);
        lifecycle.set_governs(
            "langs-a",
            Governs {
                provides: Provides {
                    languages: vec!["cpp".into()],
                    ..Provides::default()
                },
                ..Governs::default()
            },
        );
        lifecycle.set_desired("langs-a", true);
        let mut fleet = crate::providers::Loaded::default();
        for (kind, key, plugin) in [
            (Provided::ContestType, "t", "judge"),
            (Provided::ProblemType, "p", "eval"),
            (Provided::CheckerFormat, "c", "check"),
        ] {
            fleet
                .of_mut(kind)
                .insert(key.to_string(), vec![plugin.to_string()]);
        }
        lifecycle.set_fleet_loaded(fleet);
        let not_loaded = ClosedBy {
            plugin_id: "langs-a".into(),
            provides: Provided::Language,
            reason: ClosedReason::NotLoaded,
        };
        let closure = lifecycle.problem_closure(lifecycle.needs("t", "p", "c", None, None), None);
        assert_eq!(
            closure.closed_languages,
            vec![ClosedLanguage {
                language: "cpp".into(),
                closed_by: not_loaded.clone(),
            }]
        );
        assert_eq!(closure.closed_by, Some(not_loaded.clone()));
        // Work in the language is closed by the same plugin, for the same
        // reason.
        assert_eq!(
            lifecycle.closed_by(lifecycle.needs("t", "p", "c", Some("cpp"), None)),
            Some(not_loaded)
        );
    }

    /// A key resolves to the enabled plugin providing it whose id sorts
    /// first, whatever is loaded here: a replica with only a later provider
    /// loaded does not run the key on it. With every provider disabled the
    /// key is closed, and a key no plugin recorded resolves locally.
    #[test]
    fn a_key_resolves_to_its_fleet_wide_provider_only() {
        use crate::providers::{FleetProvider, Unresolved, resolve};
        use crate::registry::{ContestTypeHandlers, Providers};
        let lifecycle = PluginLifecycle::default();
        for id in ["a-contest", "b-contest"] {
            lifecycle.set_governs(
                id,
                Governs {
                    provides: Provides {
                        contest_types: vec!["t".into()],
                        ..Provides::default()
                    },
                    ..Governs::default()
                },
            );
            lifecycle.set_desired(id, true);
        }
        let mut here: Providers<ContestTypeHandlers> = Providers::default();
        for key in ["t", "unrecorded"] {
            here.insert(
                key.into(),
                ContestTypeHandlers {
                    plugin_id: "b-contest".into(),
                    submission_fn: "s".into(),
                    code_run_fn: "r".into(),
                    submission_admission: false,
                    follows_contest_clock: false,
                    pass_fail: false,
                },
            );
        }
        let kind = Provided::ContestType;
        let resolved = |key: &str| {
            resolve(&here, lifecycle.provider(kind, key), kind, key).map(|h| h.plugin_id)
        };

        assert_eq!(
            lifecycle.provider(kind, "t"),
            FleetProvider::Plugin("a-contest".into())
        );
        assert_eq!(
            resolved("t"),
            Err(Unresolved {
                kind,
                key: "t".into(),
                provider: Some("a-contest".into()),
            }),
            "b-contest is loaded here, but a-contest provides the key"
        );
        lifecycle.set_desired("a-contest", false);
        assert_eq!(resolved("t"), Ok("b-contest".into()));
        lifecycle.set_desired("b-contest", false);
        assert_eq!(lifecycle.provider(kind, "t"), FleetProvider::Closed);
        assert_eq!(
            lifecycle.provider(kind, "unrecorded"),
            FleetProvider::Unknown
        );
        assert_eq!(resolved("unrecorded"), Ok("b-contest".into()));
    }

    /// Work needs exactly the plugins it uses: its problem's checker only
    /// when the problem type's fleet-wide evaluator declared it uses one,
    /// and its language's resolver. A disabled checker closes only work
    /// whose evaluator checks with it; a disabled language plugin closes
    /// work in that language.
    #[test]
    fn work_needs_a_checker_only_when_its_evaluator_uses_one() {
        let lifecycle = providers(true, true, false);
        let checked = lifecycle.needs("t", "p", "c", Some("cpp"), None);
        assert_eq!(checked.checker_format, Some("c"));
        assert_eq!(
            lifecycle.closed_by(checked).map(|c| c.provides),
            Some(Provided::CheckerFormat)
        );

        lifecycle.set_governs(
            "eval",
            Governs {
                provides: Provides {
                    problem_types: vec!["p".into()],
                    ..Provides::default()
                },
                unchecked_problem_types: vec!["p".into()],
                ..Governs::default()
            },
        );
        let unchecked = lifecycle.needs("t", "p", "c", Some("cpp"), None);
        assert_eq!(unchecked.checker_format, None);
        assert_eq!(lifecycle.closed_by(unchecked), None);

        lifecycle.set_governs(
            "langs",
            Governs {
                provides: Provides {
                    languages: vec!["cpp".into()],
                    ..Provides::default()
                },
                ..Governs::default()
            },
        );
        lifecycle.set_desired("langs", false);
        assert_eq!(
            lifecycle.closed_by(unchecked),
            Some(ClosedBy {
                plugin_id: "langs".into(),
                provides: Provided::Language,
                reason: broccoli_api_types::visibility::ClosedReason::Disabled,
            })
        );
        assert_eq!(
            lifecycle.closed_by(lifecycle.needs("t", "p", "c", None, None)),
            None
        );
    }

    /// Work whose key's fleet-wide provider is enabled but loaded on no live
    /// replica waits for it, closed by that provider as not loaded, the way
    /// work of a disabled provider waits: it never takes another provider of
    /// the key, and it is open again once a replica has the provider loaded.
    #[test]
    fn work_whose_provider_is_loaded_nowhere_is_closed_by_it_until_one_loads_it() {
        use broccoli_api_types::visibility::ClosedReason;
        let lifecycle = providers(true, true, true);
        let needs = lifecycle.needs("t", "p", "c", None, None);
        let mut fleet = crate::providers::Loaded::default();
        for (kind, key, plugin) in [
            (Provided::ContestType, "t", "judge"),
            (Provided::CheckerFormat, "c", "check"),
        ] {
            fleet
                .of_mut(kind)
                .insert(key.to_string(), vec![plugin.to_string()]);
        }
        lifecycle.set_fleet_loaded(fleet.clone());
        assert_eq!(
            lifecycle.closed_by(needs),
            Some(ClosedBy {
                plugin_id: "eval".into(),
                provides: Provided::ProblemType,
                reason: ClosedReason::NotLoaded,
            })
        );
        assert_eq!(
            lifecycle.parked_by(needs, common::SubmissionStatus::Queued),
            lifecycle.closed_by(needs)
        );
        fleet
            .of_mut(Provided::ProblemType)
            .insert("p".into(), vec!["eval".into()]);
        lifecycle.set_fleet_loaded(fleet);
        assert_eq!(lifecycle.closed_by(needs), None);
    }

    /// What is stored, checked and hooked per plugin follows the plugin a
    /// key runs on: a contest type's owner, for its configs, config issues
    /// and hooks, is its fleet-wide provider even on a replica that has only
    /// another provider loaded, and that other provider owns nothing of it.
    #[tokio::test]
    async fn a_types_owner_is_its_fleet_wide_provider_on_every_replica() {
        use crate::registry::{ContestTypeHandlers, Providers, TypeProviders};
        let lifecycle = std::sync::Arc::new(PluginLifecycle::default());
        for id in ["a-contest", "b-contest"] {
            lifecycle.set_governs(
                id,
                Governs {
                    provides: Provides {
                        contest_types: vec!["t".into()],
                        ..Provides::default()
                    },
                    ..Governs::default()
                },
            );
            lifecycle.set_desired(id, true);
        }
        let mut here: Providers<ContestTypeHandlers> = Providers::default();
        here.insert(
            "t".into(),
            ContestTypeHandlers {
                plugin_id: "b-contest".into(),
                submission_fn: "s".into(),
                code_run_fn: "r".into(),
                submission_admission: false,
                follows_contest_clock: false,
                pass_fail: false,
            },
        );
        let types = TypeProviders::new(
            std::sync::Arc::new(tokio::sync::RwLock::new(here)),
            Default::default(),
            Default::default(),
            lifecycle.clone(),
        );
        assert_eq!(
            types.of_contest_type("t").await.as_deref(),
            Some("a-contest")
        );
        assert_eq!(types.provided_by("a-contest").await.contest_types, ["t"]);
        assert!(
            types
                .provided_by("b-contest")
                .await
                .contest_types
                .is_empty()
        );

        lifecycle.set_desired("a-contest", false);
        assert_eq!(
            types.of_contest_type("t").await.as_deref(),
            Some("b-contest")
        );
    }

    #[test]
    fn closed_work_names_the_plugin_and_what_it_provides_for_the_work() {
        let queued = common::SubmissionStatus::Queued;
        let needs = Needs {
            contest_type: "t",
            problem_type: "p",
            checker_format: Some("c"),
            language: None,
            checker_language: None,
        };
        let closed = |provides, plugin_id: &str| {
            Some(ClosedBy {
                plugin_id: plugin_id.into(),
                provides,
                reason: broccoli_api_types::visibility::ClosedReason::Disabled,
            })
        };
        assert_eq!(providers(true, true, true).closed_by(needs), None);
        assert_eq!(
            providers(true, false, true).parked_by(needs, queued),
            closed(Provided::ProblemType, "eval"),
        );
        assert_eq!(
            providers(true, true, false).parked_by(needs, queued),
            closed(Provided::CheckerFormat, "check"),
        );
        // The contest type is what work of it needs first.
        assert_eq!(
            providers(false, false, false).parked_by(needs, queued),
            closed(Provided::ContestType, "judge"),
        );
        // Finished work is parked by nothing.
        assert_eq!(
            providers(false, false, false).parked_by(needs, common::SubmissionStatus::Judged),
            None,
        );
    }

    /// Two replicas booting together register overlapping plugin rows. One
    /// holds the row of `a` (its insert has not committed) while the other
    /// registers `b` and `a`, listed in the order a hash map gave them: the
    /// second waits on `a` before it touches `b`, so the first registering
    /// `b` next goes through instead of deadlocking, and both finish.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn replicas_registering_the_same_plugins_together_never_deadlock() {
        use sea_orm::TransactionTrait;
        use testcontainers::runners::AsyncRunner;

        let container = common::test_util::postgres_image()
            .start()
            .await
            .expect("start postgres");
        let port = container.get_host_port_ipv4(5432).await.expect("port");
        let url = format!("postgres://postgres:postgres@127.0.0.1:{port}/postgres");
        crate::database::BootSession::acquire(
            &url,
            &crate::database::app_session(&crate::config::DatabaseConfig::default()),
        )
        .await
        .expect("boot session")
        .migrate()
        .await
        .expect("migrate");
        let connect = || async {
            common::db::DatabaseConnection::from(
                sea_orm::Database::connect(&url).await.expect("connect"),
            )
        };
        let (first, second, observer) = (connect().await, connect().await, connect().await);

        let holding = first.begin().await.expect("begin");
        register_rows(&holding, &[("a".to_string(), None)])
            .await
            .expect("insert");
        let registering = tokio::spawn(async move {
            register_rows(&second, &[("b".to_string(), None), ("a".to_string(), None)]).await
        });
        // The second replica waits on the row the first holds.
        loop {
            let waiting = observer
                .query_one_raw(Statement::from_string(
                    DbBackend::Postgres,
                    "SELECT count(*) FROM pg_stat_activity \
                     WHERE wait_event_type = 'Lock' AND query LIKE 'INSERT INTO plugin %'",
                ))
                .await
                .expect("activity")
                .expect("row")
                .try_get_by_index::<i64>(0)
                .expect("count");
            if waiting > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        holding
            .execute_unprepared("SET LOCAL lock_timeout = '10s'")
            .await
            .expect("lock timeout");
        register_rows(&holding, &[("b".to_string(), None)])
            .await
            .expect("insert");
        holding.commit().await.expect("commit");
        registering
            .await
            .expect("join")
            .expect("the second replica registers too");
        assert_eq!(
            plugin_entity::Entity::find()
                .all(&observer)
                .await
                .expect("rows")
                .len(),
            2
        );
    }

    #[test]
    fn retry_delay_doubles_and_is_capped() {
        assert_eq!(retry_delay(1), Duration::from_secs(5));
        assert_eq!(retry_delay(2), Duration::from_secs(10));
        assert_eq!(retry_delay(3), Duration::from_secs(20));
        assert_eq!(retry_delay(7), RETRY_MAX);
        assert_eq!(retry_delay(u32::MAX), RETRY_MAX);
    }
}

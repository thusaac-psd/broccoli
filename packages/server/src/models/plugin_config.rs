use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct PluginConfigResponse {
    #[schema(example = "my-plugin")]
    pub plugin_id: String,
    #[schema(example = "checker")]
    pub namespace: String,
    /// The stored config, each set secret field (`writeOnly` in
    /// `json_schema`) its ref, `{"$secret": "<ref>"}` (`KeptSecret`): a
    /// secret never leaves the server. Writing the ref back at the same item
    /// keeps the stored secret.
    pub config: serde_json::Value,
    /// Whether `config` is withheld whole (`null`): this server knows no
    /// schema for the namespace (its plugin is not installed here, or no
    /// longer declares it), so it cannot tell which fields are secret.
    pub config_withheld: bool,
    /// Why `config` is withheld when this server does not serve the plugin
    /// (it is disabled, loaded on no server, served by another server, or
    /// loaded here at another version than the fleet published): the code
    /// every route of the namespace answers here, whose text names the
    /// plugin. `None` while the plugin is served here.
    #[schema(example = "PLUGIN_NOT_LOADED_HERE")]
    pub unavailable: Option<String>,
    pub position: i32,
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub json_schema: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A namespace's config at a problem, contest or contest problem as its
/// plugin reads it, and what the scopes above give it: what the admin form
/// shows as inherited. Both come from the cascade rule the plugin SDK reads
/// configs by, shown as far as the caller may read the scopes involved.
#[derive(Serialize, ToSchema)]
pub struct ConfigCascadeResponse {
    #[schema(example = "my-plugin")]
    pub plugin_id: String,
    #[schema(example = "compilation")]
    pub namespace: String,
    /// Why every field is withheld when this server does not serve the
    /// plugin (it is disabled, loaded on no server, served by another server,
    /// or loaded here at another version than the fleet published): the code
    /// the namespace's routes answer here, whose text names the plugin.
    /// `None` while the plugin is served here.
    #[schema(example = "PLUGIN_NOT_LOADED_HERE")]
    pub unavailable: Option<String>,
    /// Whether the plugin's switch (`effective.is_enabled`) decides whether it
    /// runs here: it declares resource-scoped hooks, which run only where a
    /// scope switches it on. A plugin without any, such as a checker or a
    /// language, runs wherever a problem uses it whatever the switch says.
    pub has_resource_hooks: bool,
    /// Whether the problem never reads these settings: the plugin provides
    /// only problem types and checker formats, and the problem judges with
    /// none of them, such as an interactive evaluator's settings on a batch
    /// problem. Always `false` at a contest, which has no single type.
    pub unused_by_problem: bool,
    /// The config a problem reads that stores nothing narrower than this
    /// target, this target's own row included.
    pub effective: ConfigCascadeView,
    /// The same without this target's own row: what it inherits, and from
    /// which scope each field comes (`fields`).
    pub inherited: ConfigCascadeView,
}

/// An effective config as a caller may see it. A scope's row is shown only to
/// a caller who may read it directly: the plugin-wide row needs
/// `plugin:manage`, a problem's `problem:edit`, a contest's or contest
/// problem's `contest:manage`. A top-level field a hidden row sets is named in
/// `withheld` and left out of `config`.
#[derive(Serialize, ToSchema)]
pub struct ConfigCascadeView {
    pub config: serde_json::Value,
    pub source: broccoli_server_sdk::types::ConfigSource,
    pub is_enabled: bool,
    /// Where each top-level field comes from: the scope whose row sets it,
    /// else the plugin-wide row, else the schema's defaults.
    pub fields: std::collections::BTreeMap<String, broccoli_server_sdk::types::ConfigSource>,
    /// The top-level fields left out of `config` because a scope the caller
    /// may not read sets them.
    pub withheld: Vec<String>,
    /// Each scope's row the caller may read; `null` for a scope that does not
    /// apply here or that the caller may not read.
    pub levels: CascadeLevelsView,
}

/// [`ConfigCascadeView::levels`].
#[derive(Serialize, ToSchema)]
pub struct CascadeLevelsView {
    pub contest_problem: Option<broccoli_server_sdk::types::CascadeLevel>,
    pub contest: Option<broccoli_server_sdk::types::CascadeLevel>,
    pub problem: Option<broccoli_server_sdk::types::CascadeLevel>,
    pub plugin: Option<broccoli_server_sdk::types::CascadeLevel>,
}

/// A config to store. Whether the plugin runs here is not part of it: that is
/// the plugin's enablement at the scope (`PluginEnablement`), set on its own.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpsertPluginConfigRequest {
    pub config: serde_json::Value,
    /// The row's position. Left out, a stored row keeps its position and a
    /// new row gets 0.
    #[serde(default)]
    pub position: Option<i32>,
}

impl UpsertPluginConfigRequest {
    pub(crate) fn row_settings(&self) -> crate::services::plugin_config::RowSettings {
        crate::services::plugin_config::RowSettings {
            position: self.position,
        }
    }
}

/// Whether a plugin runs at one problem, contest, problem in a contest, or
/// everywhere: the scope's own record, one per plugin whatever configs it
/// stores there. The most specific scope with a record decides, and a scope
/// with none leaves it to the next scope up (contest problem, contest,
/// problem, plugin-wide); a plugin no scope switches on does not run.
#[derive(Serialize, ToSchema)]
pub struct PluginEnablement {
    #[schema(example = "my-plugin")]
    pub plugin_id: String,
    /// `true` or `false` when this scope decides; `null` when it has no
    /// record and leaves it to the scope above.
    pub enabled: Option<bool>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetPluginEnablementRequest {
    /// `true` or `false` decides at this scope; `null` removes the scope's
    /// record and leaves it to the scope above. Required: a body that leaves
    /// it out says nothing, so it is refused rather than read as `null`.
    #[serde(deserialize_with = "Option::<bool>::deserialize")]
    #[schema(required = true)]
    pub enabled: Option<bool>,
}

pub mod config_key {
    pub fn problem(problem_id: i32) -> String {
        problem_id.to_string()
    }

    pub fn contest_problem(contest_id: i32, problem_id: i32) -> String {
        format!("{contest_id}:{problem_id}")
    }

    pub fn contest(contest_id: i32) -> String {
        contest_id.to_string()
    }

    pub fn plugin(plugin_id: &str) -> String {
        plugin_id.to_string()
    }

    pub fn contest_problem_by_problem_like(problem_id: i32) -> String {
        format!("%:{problem_id}")
    }

    pub fn contest_problem_by_contest_like(contest_id: i32) -> String {
        format!("{contest_id}:%")
    }
}

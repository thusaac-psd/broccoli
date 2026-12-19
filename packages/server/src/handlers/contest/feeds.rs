//! The feeds loaded plugins serve for a contest (`[[server.feeds]]`), so a
//! reader finds the plugin that serves a kind of feed, and its route, without
//! naming the plugin.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use plugin_core::registry::PluginStatus;
use serde::{Deserialize, Serialize};
use tracing::instrument;
use utoipa::{IntoParams, ToSchema};

use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::path::AppPath;
use crate::extractors::query::AppQuery;
use crate::state::AppState;
use crate::utils::contest::{find_contest, publishes_results};

use super::team_images::reads_board;

#[derive(Debug, Deserialize, IntoParams)]
pub struct ContestFeedsQuery {
    /// The kind of feed (`deliveries`).
    pub kind: String,
}

/// One feed of a contest.
#[derive(Debug, Serialize, ToSchema)]
pub struct ContestFeed {
    /// The plugin that serves it.
    #[schema(example = "venue-desk")]
    pub plugin_id: String,
    #[schema(example = "deliveries")]
    pub kind: String,
    /// The route that serves it, for this contest, as the plugin proxy
    /// serves the plugin's routes. It keeps its own access rule.
    #[schema(example = "/api/plugins/venue-desk/contests/7/deliveries")]
    pub path: String,
    /// The key, in the plugin's own translations, of the feed's name.
    #[schema(example = "venue-desk.feed.deliveries")]
    pub label: String,
}

/// Every feed of `kind` that `manifests` declare, for contest `contest_id`,
/// sorted by plugin id.
fn feeds_of<'a>(
    manifests: impl Iterator<Item = (&'a str, &'a plugin_core::manifest::PluginManifest)>,
    kind: &str,
    contest_id: i32,
) -> Vec<ContestFeed> {
    let mut feeds = Vec::new();
    for (plugin_id, manifest) in manifests {
        let Some(server) = &manifest.server else {
            continue;
        };
        // A loaded plugin's feeds passed this check when it loaded.
        let Ok(params) = server.feed_contest_params() else {
            continue;
        };
        for (feed, param) in server.feeds.iter().zip(params) {
            if feed.kind == kind {
                feeds.push(ContestFeed {
                    plugin_id: plugin_id.to_string(),
                    kind: feed.kind.clone(),
                    path: feed
                        .route
                        .replace(&format!("{{{param}}}"), &contest_id.to_string()),
                    label: feed.label.clone(),
                });
            }
        }
    }
    feeds.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
    feeds
}

#[utoipa::path(
    get,
    path = "/{id}/feeds",
    tag = "Contests",
    operation_id = "listContestFeeds",
    summary = "Find the plugins that serve a kind of feed for a contest",
    description = "Lists, for the contest, the feeds of `kind` that the plugins loaded on this server declare (`[[server.feeds]]`): the plugin, the route that serves the feed for this contest and the key of its name in the plugin's translations. A broadcast program finds a delivery feed this way without naming the plugin that serves it. Each route keeps its own access rule and may still refuse the reader, or answer that the contest does not use it. Read by whoever may read the contest's board: a broadcast key for the contest (the `X-Broadcast-Key` header), anyone while the contest is active and publishes its results, or a signed-in user who can read the contest. Any other reader gets 404.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ContestFeedsQuery,
        ("X-Broadcast-Key" = Option<String>, Header, description = "A broadcast key for this contest"),
    ),
    responses(
        (status = 200, description = "The feeds, by plugin id", body = Vec<ContestFeed>),
        (status = 401, description = "The broadcast key is malformed, unknown or revoked (BROADCAST_KEY_INVALID)", body = ErrorBody),
        (status = 404, description = "No such contest for this reader (NOT_FOUND)", body = ErrorBody),
    ),
)]
#[instrument(skip(state, auth_user, headers), fields(id))]
pub async fn list_contest_feeds(
    auth_user: Option<AuthUser>,
    State(state): State<AppState>,
    AppPath(id): AppPath<i32>,
    AppQuery(query): AppQuery<ContestFeedsQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<ContestFeed>>, AppError> {
    let contest = find_contest(&state.db, id).await?;
    let publishes = publishes_results(&contest, state.clock.now());
    if !reads_board(&state, id, publishes, auth_user.as_ref(), &headers).await? {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    let registry = state.plugins.get_registry();
    let registry = registry
        .read()
        .map_err(|_| AppError::Internal("plugin registry lock poisoned".into()))?;
    let loaded = registry
        .values()
        .filter(|entry| entry.status == PluginStatus::Loaded)
        .map(|entry| (entry.id.as_str(), &entry.manifest));
    Ok(Json(feeds_of(loaded, &query.kind, id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(toml: &str) -> plugin_core::manifest::PluginManifest {
        toml::from_str(toml).unwrap()
    }

    #[test]
    fn a_feed_is_listed_by_kind_with_its_contest_filled_in() {
        let desk = manifest(
            "name = \"b\"\nversion = \"0.1.0\"\n[server]\nentry = \"x.wasm\"\n\
             [[server.routes]]\nmethod = \"GET\"\npath = \"/api/plugins/b/contests/{cid}/deliveries\"\n\
             handler = \"h\"\naccess = \"spectator\"\ncontest = \"{cid}\"\n\
             [[server.feeds]]\nkind = \"deliveries\"\nroute = \"/api/plugins/b/contests/{cid}/deliveries\"\n\
             label = \"b.feed\"\n",
        );
        let other = manifest("name = \"a\"\nversion = \"0.1.0\"\n[server]\nentry = \"x.wasm\"\n");
        let feeds = feeds_of([("b", &desk), ("a", &other)].into_iter(), "deliveries", 7);
        assert_eq!(feeds.len(), 1);
        assert_eq!(feeds[0].plugin_id, "b");
        assert_eq!(feeds[0].path, "/api/plugins/b/contests/7/deliveries");
        assert_eq!(feeds[0].label, "b.feed");
        assert!(feeds_of([("b", &desk)].into_iter(), "runs", 7).is_empty());
    }
}

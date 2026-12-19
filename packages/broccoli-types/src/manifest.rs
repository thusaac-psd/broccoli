//! The `plugin.toml` manifest format, shared by the host that loads plugins
//! and the developer tooling that builds and packages them.

use std::collections::HashMap;
use std::fmt::Display;

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct PluginManifest {
    pub name: String,
    pub version: String,
    pub description: Option<String>,

    pub server: Option<ServerConfig>,

    pub web: Option<WebConfig>,

    #[serde(default)]
    pub translations: HashMap<String, String>,

    /// Set on a language pack: the plugin that provides the host's own text
    /// in one locale.
    pub language_pack: Option<LanguagePack>,

    #[serde(default)]
    pub config: HashMap<String, ConfigNamespace>,

    /// `[package_formats.<id>]`: the problem package formats this plugin
    /// reads, each turned into a [`crate::types::PackagePlan`] by its
    /// `analyze` function.
    #[serde(default)]
    pub package_formats: std::collections::BTreeMap<String, PackageFormat>,
}

/// A problem package format a plugin reads (`[package_formats.<id>]`): a
/// ZIP archive another judge or a problem preparation system exports, which
/// the host unpacks, recognizes by [`PackageFormat::detect`] and hands to the
/// plugin's [`PackageFormat::analyze`] function as a
/// [`crate::types::PackageAnalyzeInput`]. The plugin answers what the package
/// holds as a [`crate::types::PackagePlan`], which the host shows for review
/// and imports as a problem. Test data never passes through the plugin: the
/// plan names it by its path in the package.
///
/// The format's name and the text that tells a setter how to export one come
/// from the plugin's translations, `<plugin>.packageFormat.<id>.title` and
/// `<plugin>.packageFormat.<id>.hint`.
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageFormat {
    /// Paths, relative to the package root, of files that mark a package of
    /// this format: the package is one when it holds any of them. A package
    /// whose files all sit in one top-level directory is read from inside it.
    pub detect: Vec<String>,
    /// Patterns, relative to the package root, of the files whose text the
    /// plugin reads (descriptors, statements, checker and interactor
    /// sources). `*` matches within one path segment and `**` across
    /// segments. Every other file is listed by path and size only.
    #[serde(default)]
    pub read: Vec<String>,
    /// The plugin function that analyzes a package. Requires a `[server]`
    /// entry.
    pub analyze: String,
}

impl PackageFormat {
    /// Whether `path`, relative to the package root, is one this format
    /// reads the text of ([`PackageFormat::read`]).
    pub fn reads(&self, path: &str) -> bool {
        self.read.iter().any(|pattern| glob_matches(pattern, path))
    }
}

/// Whether `path` matches `pattern`, where `*` matches any run of characters
/// within one `/`-separated segment and `**` (a whole segment) any number of
/// segments, none included.
pub fn glob_matches(pattern: &str, path: &str) -> bool {
    fn segments(pattern: &[&str], path: &[&str]) -> bool {
        match pattern.split_first() {
            None => path.is_empty(),
            Some((&"**", rest)) => (0..=path.len()).any(|skip| segments(rest, &path[skip..])),
            Some((first, rest)) => path.split_first().is_some_and(|(segment, tail)| {
                segment_matches(first, segment) && segments(rest, tail)
            }),
        }
    }
    fn segment_matches(pattern: &str, segment: &str) -> bool {
        match pattern.split_once('*') {
            None => pattern == segment,
            Some((prefix, rest)) => {
                let Some(tail) = segment.strip_prefix(prefix) else {
                    return false;
                };
                (0..=tail.len())
                    .filter(|at| tail.is_char_boundary(*at))
                    .any(|at| segment_matches(rest, &tail[at..]))
            }
        }
    }
    let pattern: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = path.split('/').collect();
    segments(&pattern, &path)
}

/// What a language pack declares: `[language_pack] locale = "<locale>"`. Its
/// translation file for that locale holds the host's text in the locale;
/// one enabled plugin at a time provides a locale's host text. A pack
/// declares translations only: no `[server]`, `[web]` or `[config]`.
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LanguagePack {
    pub locale: String,
}

impl PluginManifest {
    pub fn has_server(&self) -> bool {
        self.server.is_some()
    }

    pub fn has_web(&self) -> bool {
        self.web.is_some()
    }

    pub fn has_translations(&self) -> bool {
        !self.translations.is_empty()
    }

    /// The locale whose host text this plugin provides, when it is a
    /// language pack ([`LanguagePack`]). Only its translation file for that
    /// locale may carry keys outside the plugin's own.
    pub fn host_locale(&self) -> Option<&str> {
        self.language_pack.as_ref().map(|pack| pack.locale.as_str())
    }

    /// Paths, relative to the plugin directory, of the files and
    /// directories the host loads for this plugin besides `plugin.toml`: the
    /// server entry point, the web root, translation files and
    /// included config schemas. Together they identify what a replica would
    /// actually run, without sweeping in build output or sources that happen
    /// to sit in the same directory.
    pub fn loaded_paths(&self) -> Vec<&str> {
        let mut paths = Vec::new();
        if let Some(server) = &self.server {
            paths.push(server.entry.as_str());
        }
        if let Some(web) = &self.web {
            paths.push(web.root.as_str());
        }
        paths.extend(self.translations.values().map(String::as_str));
        paths.extend(self.config.values().filter_map(|ns| ns.schema.as_deref()));
        paths.sort_unstable();
        paths.dedup();
        paths
    }

    /// The permissions this plugin's routes require. Together with the host
    /// catalog ([`crate::permissions::ALL`]) they are every permission a role
    /// grant can mean something for.
    pub fn declared_permissions(&self) -> impl Iterator<Item = &str> {
        self.server
            .iter()
            .flat_map(|server| &server.routes)
            .filter_map(|route| route.permission.as_deref())
    }

    pub fn is_hollow(&self) -> bool {
        !self.has_server() && !self.has_web() && !self.has_translations()
    }
}

impl Display for PluginManifest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (v{})", self.name, self.version)
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ServerConfig {
    pub entry: String,

    #[serde(default)]
    pub permissions: Vec<String>,

    #[serde(default)]
    pub routes: Vec<ServerRouteConfig>,

    #[serde(default)]
    pub hooks: Vec<HookDeclaration>,

    #[serde(default)]
    pub queries: Vec<ServerQuery>,

    #[serde(default)]
    pub timers: Vec<ServerTimer>,

    /// `[server.sql]`: what the plugin's raw SQL may read beyond the default.
    #[serde(default)]
    pub sql: SqlConfig,

    /// The checker format, one this plugin registers, that a problem gets
    /// when it names none. The host uses it while this plugin is the one
    /// loaded plugin that declares a default; otherwise a new problem must
    /// name its checker format.
    #[serde(default)]
    pub default_checker_format: Option<String>,

    /// The contest types this plugin registers that judge practice: a
    /// submission to a problem outside any contest. A type not listed judges
    /// only inside a contest, so the host neither offers nor accepts it as a
    /// problem's default contest type and refuses a practice submission
    /// under it before it is queued.
    #[serde(default)]
    pub practice_contest_types: Vec<String>,

    /// `[server.archive]`: the function that adds this plugin's records of a
    /// contest to a contest archive. Declaring it is the opt-in.
    #[serde(default)]
    pub archive: Option<ServerArchive>,

    /// `[[server.feeds]]`: what this plugin serves for a contest under a kind
    /// other plugins read without naming it ([`ServerFeed`]).
    #[serde(default)]
    pub feeds: Vec<ServerFeed>,
}

/// A `[[server.feeds]]` declaration: one of the plugin's own `GET` routes
/// that names a contest, served as a feed of `kind` (`deliveries`). The host
/// lists every loaded plugin's feeds of a kind for a contest
/// (`listContestFeeds`), so a reader finds the plugin that serves one, and
/// its route, without naming it. The route keeps its own access rule: the
/// listing only tells where it is.
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServerFeed {
    /// Lowercase ASCII letters, digits and dashes.
    pub kind: String,
    /// The path of one of the plugin's `GET` routes, as it declares it.
    pub route: String,
    /// The key, in the plugin's own translations, of the feed's name as a
    /// reader shows it.
    pub label: String,
}

impl ServerConfig {
    /// Each feed's route checked against the plugin's routes: a declared
    /// `GET` route that names a contest. Answers, per feed, the path
    /// parameter that names it.
    pub fn feed_contest_params(&self) -> Result<Vec<String>, String> {
        let mut params = Vec::new();
        for feed in &self.feeds {
            let kind_ok = !feed.kind.is_empty()
                && feed
                    .kind
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if !kind_ok {
                return Err(format!(
                    "feed kind '{}' must be lowercase letters, digits and dashes",
                    feed.kind
                ));
            }
            if feed.label.trim().is_empty() {
                return Err(format!("feed '{}' names no label", feed.kind));
            }
            let route = self
                .routes
                .iter()
                .find(|r| r.path == feed.route && r.method.eq_ignore_ascii_case("GET"))
                .ok_or_else(|| {
                    format!(
                        "feed '{}' names {}, which is not one of the plugin's GET routes",
                        feed.kind, feed.route
                    )
                })?;
            let contest = match route.access()? {
                RouteAccess::Spectator { contest, .. } | RouteAccess::Broadcast { contest, .. } => {
                    contest
                }
                RouteAccess::SignedIn {
                    target: RouteTarget::Contest(target),
                    ..
                } => target.contest,
                RouteAccess::Public | RouteAccess::SignedIn { .. } => {
                    return Err(format!(
                        "feed '{}' names {}, which names no contest",
                        feed.kind, feed.route
                    ));
                }
            };
            params.push(contest);
        }
        Ok(params)
    }
}

/// `[server.archive]`. The host calls `function` once or more for each contest
/// an archive holds, with a [`crate::types::ArchiveContestInput`], and writes
/// the files each answer ([`crate::types::ArchiveContestOutput`]) carries
/// under the contest's `plugins/<plugin id>/` folder of the archive.
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServerArchive {
    pub function: String,
}

/// Host content columns, as `table.column`, that a plugin's SQL reads only
/// when its manifest declares them under `[server.sql] read`: contestant
/// source, test data, program output, message bodies and the diagnostics of
/// a failed judgement or run (`error_message`, which the host shows only to
/// staff with `system:view`), and the network address and session a
/// submission came from (`client_addr`, `session_id`, which the host shows
/// only to staff with `contest:review_activity`). The other columns
/// of a plugin-readable host table are readable to every plugin with the
/// `sql` permission. Credentials are in no table a plugin can read and are
/// never grantable.
pub const SQL_READ_SCOPES: &[&str] = &[
    "clarification.content",
    "clarification_reply.content",
    "code_run.compile_output",
    "code_run.custom_test_cases",
    "code_run.error_message",
    "code_run.files",
    "code_run_result.checker_output",
    "code_run_result.stderr",
    "code_run_result.stdout",
    "problem.content",
    "submission.client_addr",
    "submission.compile_output",
    "submission.error_message",
    "submission.files",
    "submission.session_id",
    "submission_judgement.compile_output",
    "submission_judgement.error_message",
    "test_case.expected_output",
    "test_case.expected_output_blob_hash",
    "test_case.expected_output_preview",
    "test_case.input",
    "test_case.input_blob_hash",
    "test_case.input_preview",
    "test_case_result.checker_output",
    "test_case_result.stderr",
    "test_case_result.stdout",
];

/// `[server.sql]`.
#[derive(Debug, Default, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SqlConfig {
    /// Content columns the plugin reads, each one of [`SQL_READ_SCOPES`].
    #[serde(default)]
    pub read: Vec<SqlReadScope>,
}

/// One entry of [`SQL_READ_SCOPES`]; any other string fails to parse.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct SqlReadScope(String);

impl SqlReadScope {
    pub fn parse(scope: &str) -> Result<Self, String> {
        if SQL_READ_SCOPES.contains(&scope) {
            Ok(Self(scope.to_string()))
        } else {
            Err(format!(
                "unknown SQL read scope '{scope}'; the grantable scopes are: {}",
                SQL_READ_SCOPES.join(", ")
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The host table the scope belongs to.
    pub fn table(&self) -> &str {
        self.0.split_once('.').map_or("", |(table, _)| table)
    }

    /// The column it grants.
    pub fn column(&self) -> &str {
        self.0.split_once('.').map_or("", |(_, column)| column)
    }
}

impl<'de> Deserialize<'de> for SqlReadScope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct HookDeclaration {
    pub topic: String,
    pub function: String,
    #[serde(default)]
    pub scope: HookScope,
    #[serde(default)]
    pub mode: HookMode,
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum HookScope {
    /// Runs where the plugin applies: for a problem, contest, or contest
    /// problem whose plugin config enables it, and always for submissions to
    /// a contest whose type this plugin registered. See
    /// `server::hooks::resource_enablements`.
    #[default]
    Resource,
    /// Runs for every event on the server.
    Global,
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum HookMode {
    #[default]
    Blocking,
    Notify,
}

/// A `[[server.queries]]` declaration. Unlike `[[server.hooks]]` (which
/// answers "should this event proceed"), a query answers "here is a decision
/// for each of these resources" -- e.g. the visibility kernel's per-resource
/// access query. Declaring a query is itself the opt-in; it requires no
/// separate permission grant.
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ServerQuery {
    pub topic: String,
    pub function: String,
    /// For a `visibility` query: the kinds of resource it decides when they
    /// are read outside any contest, through the problemset (a problem part
    /// of a problem one of its contests holds, a submission made outside a
    /// contest). While the plugin cannot answer, such a read of a declared
    /// kind is withheld, failing closed; a read of a kind it does not declare
    /// follows the host's rules alone. Contests and clarifications are only
    /// ever read in a contest, so they are refused here.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "kinds_read_outside_a_contest"
    )]
    pub outside_contest: Vec<VisibilityKind>,
    /// For a `visibility` query: the only kinds of resource it decides. A
    /// resource of any other kind is never sent to it and follows the host's
    /// rules alone, so a read of that kind is shared by every viewer the
    /// host rules show alike. Empty: it decides every kind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decides: Vec<VisibilityKind>,
}

/// `outside_contest`, refusing the kinds only ever read in a contest.
fn kinds_read_outside_a_contest<'de, D>(deserializer: D) -> Result<Vec<VisibilityKind>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let kinds = Vec::<VisibilityKind>::deserialize(deserializer)?;
    match kinds.iter().find(|kind| kind.only_in_a_contest()) {
        Some(kind) => Err(serde::de::Error::custom(format!(
            "outside_contest names '{}', which is only ever read in a contest",
            kind.as_str()
        ))),
        None => Ok(kinds),
    }
}

/// A kind of resource the visibility kernel decides ([`ServerQuery::decides`],
/// [`ServerQuery::outside_contest`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VisibilityKind {
    Problem,
    Sample,
    Attachment,
    Submission,
    Contest,
    Clarification,
}

impl VisibilityKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::Problem,
        Self::Sample,
        Self::Attachment,
        Self::Submission,
        Self::Contest,
        Self::Clarification,
    ];

    /// Whether a resource of this kind is only ever read in a contest.
    pub fn only_in_a_contest(self) -> bool {
        matches!(self, Self::Contest | Self::Clarification)
    }

    /// The kind as the visibility query names a resource's `kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Problem => "problem",
            Self::Sample => "sample",
            Self::Attachment => "attachment",
            Self::Submission => "submission",
            Self::Contest => "contest",
            Self::Clarification => "clarification",
        }
    }
}

/// A `[[server.timers]]` declaration: the function invoked when one of this
/// plugin's scheduled timers comes due. A plugin has at most one, and
/// declaring it is the opt-in for receiving callbacks -- scheduling them
/// additionally requires the `timer` permission.
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ServerTimer {
    pub function: String,
}

/// A `[[server.routes]]` entry, as written in `plugin.toml`. The host checks
/// who may call the route and reads the resources it addresses before the
/// plugin runs.
#[derive(Debug, Deserialize, Serialize, Clone)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ServerRouteConfig {
    pub method: String,

    pub path: String,

    pub handler: String,

    /// Who may call the route. Defaults to `user`.
    #[serde(default)]
    pub access: RouteAccessLevel,

    /// A permission the caller must hold.
    #[serde(default)]
    pub permission: Option<String>,

    /// The path parameter naming the contest the route acts on, as
    /// `"{contest_id}"`. The caller must be able to read the contest.
    #[serde(default)]
    pub contest: Option<String>,

    /// The path parameter naming the problem the route acts on, as
    /// `"{problem_id}"`: a problem of the route's `contest` when it declares
    /// one, else a standalone problem. The caller must be able to read the
    /// problem there.
    #[serde(default)]
    pub problem: Option<String>,

    /// The contest type the route serves. A contest of another type is not
    /// found.
    #[serde(default)]
    pub contest_type: Option<String>,

    /// The route's answer is a read every viewer of one class shares: see
    /// [`SharedRead`]. Only a `GET` route may declare it.
    #[serde(default)]
    pub shared: Option<SharedRead>,

    /// The route's answer holds a list the host pages for each caller: see
    /// [`RouteList`]. Only a `GET` route may declare it.
    #[serde(default)]
    pub list: Option<RouteList>,

    /// The broadcast key scopes a `broadcast` route takes. A key of any
    /// other scope is refused with 403 before the plugin runs. A broadcast
    /// route must name at least one, and no other route may.
    #[serde(default)]
    pub scopes: Vec<crate::types::BroadcastScope>,

    /// A `broadcast` route's limits, which the host applies before the
    /// plugin runs. A broadcast route must declare them, and no other route
    /// may.
    #[serde(default)]
    pub limits: Option<RouteLimits>,

    /// The route reads whether its contest's results are held now
    /// ([`crate::types::RouteContest::results_held`]). Only a route that
    /// names a contest and shares no answer may ask: the host asks the
    /// contest's type on each request, so no other route pays for it.
    #[serde(default)]
    pub results_held: bool,
}

/// A `[server.routes.limits]` table: the largest body a `broadcast` route
/// takes (413 past it) and the most requests one key sends it in a second
/// (429 past it, counted across every replica).
#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct RouteLimits {
    pub max_body_bytes: usize,
    pub per_second: u32,
}

impl RouteLimits {
    /// The largest `max_body_bytes` a route may declare.
    pub const MAX_BODY_BYTES: usize = 1024 * 1024;
    /// The largest `per_second` a route may declare.
    pub const MAX_PER_SECOND: u32 = 100;
}

/// A `[server.routes.list]` table: the route's answer is a JSON object whose
/// `field` holds every row of a list, in order, and the host serves each
/// caller one page of it. The handler computes the whole list once (once
/// for every viewer of a class, when the route is also `shared`) and never
/// sees the paging: the host takes these query parameters off the request
/// and answers with them.
///
/// - `page` (from 1) and `per_page` (default 50, at most 200) pick the page.
/// - `search` keeps the rows whose `search` fields contain it, ignoring case.
/// - `pin` names a row by its `key` field, which the answer carries apart
///   from the page, whatever page or search is asked (a viewer's own row).
///
/// The answer is the handler's object with `field` holding the page, plus
/// `pagination` (`page`, `per_page`, `total` rows matching the search,
/// `total_pages`) and `pinned` (the pinned row, or null).
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct RouteList {
    /// The field of the answer that holds the rows, an array.
    pub field: String,
    /// The field of a row that names it for `pin`.
    pub key: String,
    /// The fields of a row that `search` looks in.
    #[serde(default)]
    pub search: Vec<String>,
}

impl RouteList {
    /// The query parameters the host reads for a listed route.
    pub const PARAMS: [&'static str; 4] = ["page", "per_page", "search", "pin"];
}

/// A `[server.routes.shared]` table: the host computes the route's answer
/// once for every viewer of one class and serves that answer, with an
/// `ETag`, to each of them until it is `max_age_ms` old or the plugin's
/// state changes.
///
/// The handler of a shared read never learns who is asking: the request it
/// gets carries no `auth`, no headers and no body, only the viewer's class
/// ([`crate::types::SharedViewer`]: signed in or not, and the
/// permissions held) and whether the viewer is registered in the route's
/// contest. Its path parameters name the contest and problem by the ids the
/// host resolved, and its query holds only the parameters the route
/// declares in `query`. The host keys the answer by exactly that request, so an answer
/// can never depend on anything the key leaves out and no viewer is ever
/// served another's view. A handler that needs to know the viewer for some
/// request answers [`crate::types::PluginHttpResponse::per_viewer`],
/// and the host then calls it with the full request, unshared.
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SharedRead {
    /// How long an answer is served before it is computed again, in
    /// milliseconds: what a viewer may see late. At most
    /// [`SharedRead::MAX_AGE_MS`].
    pub max_age_ms: u64,
    /// The query parameters the handler reads. Every other parameter a
    /// client sends is left out of the request the handler gets, so a client
    /// varying the query is served the one answer and never makes the host
    /// compute or keep another. At most [`SharedRead::MAX_QUERY`].
    #[serde(default)]
    pub query: Vec<String>,
}

impl SharedRead {
    /// The longest a shared answer may be served.
    pub const MAX_AGE_MS: u64 = 60_000;
    /// The most query parameters a shared read may declare.
    pub const MAX_QUERY: usize = 8;
}

/// The `access` key of a route.
#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RouteAccessLevel {
    /// Anyone, signed in or not. The route addresses no contest or problem
    /// and needs no permission: core resources are never readable
    /// anonymously.
    Public,
    /// A signed-in caller.
    #[default]
    User,
    /// A signed-in participant of the route's contest, or a caller holding
    /// `contest:manage`.
    Participant,
    /// Whoever may read the route's contest, as for `user`, and, when the
    /// contest publishes its results (`public_results`), anyone else too,
    /// signed in or not. A `GET` route that names a contest and no problem
    /// or permission: it reads results, never a contest's problems.
    Spectator,
    /// A broadcast key for the route's contest, and nothing else: the
    /// program holding the key sends to it, with any method, such as a
    /// director's proposals. No person reaches it, signed in or not. A route
    /// that names a contest and no problem or permission.
    Broadcast,
}

/// Who may call a route and what it addresses, checked by the host before
/// the plugin runs. Built by [`ServerRouteConfig::access`], which refuses
/// every combination of keys the host cannot enforce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteAccess {
    /// Anyone. A bearer token, when sent, must still be valid.
    Public,
    /// A signed-in caller with a fresh token.
    SignedIn {
        permission: Option<String>,
        target: RouteTarget,
    },
    /// A reader of the contest named by the path parameter `contest`, or
    /// anyone at all while that contest publishes its results; see
    /// [`RouteAccessLevel::Spectator`].
    Spectator {
        contest: String,
        /// The only contest type the route serves.
        contest_type: Option<String>,
    },
    /// A broadcast key for the contest named by the path parameter
    /// `contest`, and only that; see [`RouteAccessLevel::Broadcast`].
    Broadcast {
        contest: String,
        /// The only contest type the route serves.
        contest_type: Option<String>,
        /// The key scopes it takes; any other is refused.
        scopes: Vec<crate::types::BroadcastScope>,
        limits: RouteLimits,
    },
}

/// The resource a signed-in route addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteTarget {
    /// No core resource.
    Nothing,
    /// A standalone problem, named by the path parameter `problem`.
    Problem { problem: String },
    /// A contest, and optionally one of its problems.
    Contest(ContestTarget),
}

/// A contest a route addresses; see [`RouteTarget::Contest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContestTarget {
    /// The path parameter naming the contest.
    pub contest: String,
    /// The path parameter naming a problem of the contest.
    pub problem: Option<String>,
    /// The only contest type the route serves.
    pub contest_type: Option<String>,
    /// The caller must be registered in the contest or hold
    /// `contest:manage`.
    pub participant: bool,
}

impl ServerRouteConfig {
    /// The route's [`RouteList`], checked: only a `GET` route lists rows,
    /// it names the fields it uses, and its handler is not also asked to
    /// read the parameters the host pages with.
    pub fn list(&self) -> Result<Option<RouteList>, String> {
        let Some(list) = self.list.clone() else {
            return Ok(None);
        };
        if !self.method.eq_ignore_ascii_case("GET") {
            return Err("only a GET route may declare `list`".into());
        }
        if list.field.is_empty() || list.key.is_empty() || list.search.iter().any(String::is_empty)
        {
            return Err("`list` names an empty field".into());
        }
        if let Some(name) = self
            .shared
            .iter()
            .flat_map(|shared| &shared.query)
            .find(|name| RouteList::PARAMS.contains(&name.as_str()))
        {
            return Err(format!(
                "`shared.query` names `{name}`, which the host reads to page the route's `list`"
            ));
        }
        Ok(Some(list))
    }

    /// The route's [`SharedRead`], checked: only a `GET` route shares its
    /// answer, for between 1 ms and [`SharedRead::MAX_AGE_MS`].
    pub fn shared(&self) -> Result<Option<SharedRead>, String> {
        let Some(shared) = self.shared.clone() else {
            return Ok(None);
        };
        if !self.method.eq_ignore_ascii_case("GET") {
            return Err("only a GET route may declare `shared`".into());
        }
        if !(1..=SharedRead::MAX_AGE_MS).contains(&shared.max_age_ms) {
            return Err(format!(
                "`shared.max_age_ms` must be between 1 and {}",
                SharedRead::MAX_AGE_MS
            ));
        }
        if shared.query.len() > SharedRead::MAX_QUERY {
            return Err(format!(
                "`shared.query` may name at most {} parameters",
                SharedRead::MAX_QUERY
            ));
        }
        let mut names = std::collections::HashSet::new();
        if let Some(bad) = shared
            .query
            .iter()
            .find(|name| name.is_empty() || !names.insert(name.as_str()))
        {
            return Err(format!(
                "`shared.query` names `{bad}` empty or twice; name each parameter once"
            ));
        }
        Ok(Some(shared))
    }

    /// The checked form of this route's access keys, or why they do not make
    /// a rule the host can enforce.
    pub fn access(&self) -> Result<RouteAccess, String> {
        let param = |key: &str, value: &Option<String>| -> Result<Option<String>, String> {
            let Some(value) = value else { return Ok(None) };
            let name = value
                .strip_prefix('{')
                .and_then(|v| v.strip_suffix('}'))
                .filter(|name| !name.is_empty())
                .ok_or_else(|| format!("{key} must name a path parameter as \"{{name}}\""))?;
            if !self.path.split('/').any(|segment| segment == value) {
                return Err(format!("{key} names {value}, which is not in the path"));
            }
            Ok(Some(name.to_string()))
        };
        let contest = param("contest", &self.contest)?;
        let problem = param("problem", &self.problem)?;
        if self.contest_type.is_some() && contest.is_none() {
            return Err("contest_type needs contest".into());
        }
        if self.results_held && contest.is_none() {
            return Err("results_held needs contest".into());
        }
        if self.results_held && self.shared.is_some() {
            return Err(
                "a shared route cannot read results_held: its answer outlives the instant".into(),
            );
        }
        if self.access != RouteAccessLevel::Broadcast
            && (!self.scopes.is_empty() || self.limits.is_some())
        {
            return Err("only a broadcast route declares `scopes` and `limits`".into());
        }
        match self.access {
            RouteAccessLevel::Spectator => {
                if !self.method.eq_ignore_ascii_case("GET") {
                    return Err("a spectator route must be a GET route".into());
                }
                if problem.is_some() || self.permission.is_some() {
                    return Err("a spectator route cannot name a problem or a permission".into());
                }
                let contest = contest.ok_or("spectator access needs contest")?;
                Ok(RouteAccess::Spectator {
                    contest,
                    contest_type: self.contest_type.clone(),
                })
            }
            RouteAccessLevel::Broadcast => {
                if problem.is_some() || self.permission.is_some() {
                    return Err("a broadcast route cannot name a problem or a permission".into());
                }
                let contest = contest.ok_or("broadcast access needs contest")?;
                if self.scopes.is_empty() {
                    return Err(
                        "a broadcast route names the key scopes it takes in `scopes`".into(),
                    );
                }
                let limits = self
                    .limits
                    .ok_or("a broadcast route declares its `limits`")?;
                if !(1..=RouteLimits::MAX_BODY_BYTES).contains(&limits.max_body_bytes) {
                    return Err(format!(
                        "`limits.max_body_bytes` is 1 to {}",
                        RouteLimits::MAX_BODY_BYTES
                    ));
                }
                if !(1..=RouteLimits::MAX_PER_SECOND).contains(&limits.per_second) {
                    return Err(format!(
                        "`limits.per_second` is 1 to {}",
                        RouteLimits::MAX_PER_SECOND
                    ));
                }
                Ok(RouteAccess::Broadcast {
                    contest,
                    contest_type: self.contest_type.clone(),
                    scopes: self.scopes.clone(),
                    limits,
                })
            }
            RouteAccessLevel::Public => {
                if contest.is_some() || problem.is_some() || self.permission.is_some() {
                    return Err(
                        "a public route cannot name a contest, a problem or a permission".into(),
                    );
                }
                Ok(RouteAccess::Public)
            }
            RouteAccessLevel::User | RouteAccessLevel::Participant => {
                let participant = self.access == RouteAccessLevel::Participant;
                let target = match (contest, problem) {
                    (Some(contest), problem) => RouteTarget::Contest(ContestTarget {
                        contest,
                        problem,
                        contest_type: self.contest_type.clone(),
                        participant,
                    }),
                    (None, _) if participant => {
                        return Err("participant access needs contest".into());
                    }
                    (None, Some(problem)) => RouteTarget::Problem { problem },
                    (None, None) => RouteTarget::Nothing,
                };
                Ok(RouteAccess::SignedIn {
                    permission: self.permission.clone(),
                    target,
                })
            }
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct WebConfig {
    pub root: String,

    pub entry: String,

    #[serde(default)]
    pub components: ComponentMap,

    #[serde(default)]
    pub slots: Vec<WebSlotConfig>,

    #[serde(default)]
    pub routes: Vec<WebRouteConfig>,

    #[serde(default)]
    pub css: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "utoipa", schema(example = json!({
    "MyComponent": "MyComponent",
    "MyPage": "MyPage"
})))]
pub struct ComponentMap(HashMap<String, String>);

#[derive(Debug, Deserialize, Serialize, Clone)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum WebSlotPosition {
    Append,
    Prepend,
    Replace,
    Before,
    After,
    Wrap,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct WebSlotConfig {
    pub name: String,

    pub position: WebSlotPosition,

    pub component: String,

    pub priority: Option<u32>,

    #[serde(default)]
    pub permission: Option<String>,

    /// Restrict rendering to contests of this type. When set, the host only
    /// renders this slot entry on the pages of a contest of this type. When
    /// unset, the slot is rendered everywhere.
    #[serde(default)]
    pub contest_type: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct WebRouteConfig {
    pub path: String,

    pub component: String,

    /// Translation key of the page's name, shown in the browser tab.
    pub title: String,

    /// What the host draws around the page: the app (sidebar, sign-in, the
    /// contest's banners) by default, or nothing, for a page a screen shows
    /// on its own, such as a browser source in streaming software.
    #[serde(default, skip_serializing_if = "PageFrame::is_app")]
    pub frame: PageFrame,
}

/// Where every page with [`PageFrame::None`] lives, and only those: the host
/// picks a page's frame from its address before any plugin has loaded, so a
/// screen never flashes the app around it.
pub const SCREEN_PATH_PREFIX: &str = "/screen/";

/// What the host draws around a plugin page.
#[derive(Debug, Deserialize, Serialize, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PageFrame {
    /// The app around the page: sidebar, session, the contest's banners.
    #[default]
    App,
    /// Nothing: the page alone, on a transparent background, with no sign-in
    /// and no error page of the host's. Its path starts with
    /// [`SCREEN_PATH_PREFIX`].
    None,
}

impl PageFrame {
    pub fn is_app(&self) -> bool {
        *self == Self::App
    }
}

/// What a stored plugin config belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ConfigScope {
    /// The plugin as a whole (its global settings).
    Plugin,
    Problem,
    Contest,
    /// One problem inside one contest.
    ContestProblem,
}

impl ConfigScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plugin => "plugin",
            Self::Problem => "problem",
            Self::Contest => "contest",
            Self::ContestProblem => "contest_problem",
        }
    }

    pub fn parse(scope: &str) -> Option<Self> {
        [
            Self::Plugin,
            Self::Problem,
            Self::Contest,
            Self::ContestProblem,
        ]
        .into_iter()
        .find(|s| s.as_str() == scope)
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ConfigNamespace {
    /// A short name for the namespace, which the settings form labels its
    /// tab by (the namespace's id when absent); `description` says more.
    pub title: Option<String>,
    pub description: Option<String>,
    /// Where this namespace can be configured. The host refuses a config for
    /// it anywhere else.
    #[serde(default)]
    pub scopes: Vec<ConfigScope>,
    pub schema: Option<String>,
    #[serde(default)]
    pub properties: HashMap<String, SchemaProperty>,
    /// Whether this namespace holds a problem's checker source files: a
    /// problem-scoped namespace with a `files` array of
    /// [`TEXT_FILE_FORMAT`] objects keyed by `filename`
    /// ([`CHECKER_SOURCE_FIELDS`]). It is set and read like any problem config;
    /// the host reads a problem's checker language from it, and readiness
    /// names it when a problem whose checker compiles it has none. A plugin
    /// declares at most one.
    #[serde(default)]
    pub checker_source: bool,
    /// Whether judging reads this namespace: a change to one of its stored
    /// configs changes what a problem is judged with, so it counts in the
    /// inputs version of every problem the config reaches (a contest-scope
    /// config each problem of the contest), and a plugin-scope one in the
    /// plugin's own inputs epoch, which every judgement it judges records. A
    /// `checker_source` namespace is one whether it says so or
    /// not ([`ConfigNamespace::is_judging_input`]).
    #[serde(default)]
    pub judging_input: bool,
    /// For a `checker_source` namespace: the checker formats whose checker
    /// compiles the stored source. Work on a problem of one of these formats
    /// needs the language its source compiles in ([`Self::checker_languages`]);
    /// a format not listed compiles nothing, whatever its source holds.
    #[serde(default)]
    pub compiles: Vec<String>,
    /// For a `checker_source` namespace: the languages its checker source
    /// compiles in, each with the file extensions (without the dot) of a
    /// primary file in that language. The primary file is the first stored
    /// file whose extension, compared case-insensitively, is listed here
    /// ([`checker_language`]); the host reads a problem's checker language
    /// from it, and the plugin compiles the source by the same rule.
    #[serde(default)]
    pub checker_languages: std::collections::BTreeMap<String, Vec<String>>,
    /// The plugin function that checks an admin's write to this namespace
    /// beyond its schema (see `types::ConfigValidateInput`). The host stores
    /// nothing it refuses, and lists stored configs it now refuses on the
    /// problem's config issues. Requires a `[server]` entry.
    #[serde(default)]
    pub validate: Option<String>,
}

/// A value that holds no secret: absent, `null` or the empty string.
fn unset(value: &serde_json::Value) -> bool {
    value.is_null() || value.as_str() == Some("")
}

/// What a write sends for a secret to clear it: `{"$clear": true}`.
pub const CLEAR_SECRET: &str = "$clear";

/// What a read shows for a secret that holds a value, and what a write sends
/// back to keep it: `{"$secret": "<ref>"}`, the opaque ref the host minted
/// when it stored that value ([`SecretRef`]).
pub const SECRET_REF: &str = "$secret";

/// Whether `value` is the marker that clears a secret ([`CLEAR_SECRET`]).
fn clears(value: &serde_json::Value) -> bool {
    value.as_object().is_some_and(|marker| {
        marker.len() == 1 && marker.get(CLEAR_SECRET) == Some(&serde_json::Value::Bool(true))
    })
}

/// The ref `value` echoes, when it is the marker a read shows a set secret
/// as ([`SECRET_REF`]).
fn echoed(value: &serde_json::Value) -> Option<&str> {
    let marker = value.as_object()?;
    (marker.len() == 1)
        .then(|| marker.get(SECRET_REF)?.as_str())
        .flatten()
}

/// The marker a read shows a secret holding ref `id` as ([`SECRET_REF`]).
fn ref_marker(id: &str) -> serde_json::Value {
    serde_json::json!({ SECRET_REF: id })
}

/// One step to a secret by identity: a field, or the item of an array whose
/// key field (the array's `key`) holds `value`. A secret belongs to the item
/// it was set on, never to a position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretStep {
    Field(String),
    Item {
        key: String,
        value: serde_json::Value,
    },
}

/// A secret field that holds a value: `path` names it in the config as it
/// is (`stations[0].token`), `identity` by its items' keys.
#[derive(Debug, Clone, PartialEq)]
pub struct SetSecret {
    pub path: String,
    pub identity: Vec<SecretStep>,
}

/// The opaque ref of one stored secret: minted each time a write sends a
/// value for it at `identity`, kept while writes send the ref back. A read
/// shows the ref in
/// place of the value, and a write keeps the stored value only where it
/// sends the ref back, so a secret is kept only for an item the writer
/// read. A bundle carries the refs and never the values: an import keeps
/// what the target stores only where the target's ref is the bundle's, the
/// same stored secret.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecretRef {
    pub identity: Vec<SecretStep>,
    #[serde(rename = "ref")]
    pub id: String,
}

/// The ref `refs` holds for the secret at `identity`.
fn ref_at<'a>(refs: &'a [SecretRef], identity: &[SecretStep]) -> Option<&'a str> {
    refs.iter()
        .find(|stored| stored.identity == identity)
        .map(|stored| stored.id.as_str())
}

/// What a [`each_secret`] visitor gets for each secret field: its path, its
/// identity, the object that holds it, its key there, and whether that
/// object requires it.
type SecretVisit<'a> = dyn FnMut(&str, &[SecretStep], &mut serde_json::Map<String, serde_json::Value>, &str, bool)
    + 'a;

/// Calls `visit` with each secret field of `value` that `properties`
/// declare, inside nested objects and array items too, with its path
/// (`stations[0].token`) and its identity, each item named by its array's
/// key field.
fn each_secret(
    properties: &HashMap<String, SchemaProperty>,
    required: &[String],
    value: &mut serde_json::Value,
    path: &str,
    identity: &mut Vec<SecretStep>,
    visit: &mut SecretVisit<'_>,
) {
    let serde_json::Value::Object(fields) = value else {
        return;
    };
    let mut keys: Vec<&String> = properties.keys().collect();
    keys.sort();
    for key in keys {
        let property = &properties[key];
        let at = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        identity.push(SecretStep::Field(key.clone()));
        if property.secret {
            visit(&at, identity, fields, key, required.contains(key));
        } else if let Some(child) = fields.get_mut(key) {
            each_secret(
                &property.properties,
                property.required.as_deref().unwrap_or_default(),
                child,
                &at,
                identity,
                visit,
            );
            if let (Some(items), serde_json::Value::Array(elements)) = (&property.items, child) {
                for (i, element) in elements.iter_mut().enumerate() {
                    let item = SecretStep::Item {
                        key: property.key.clone().unwrap_or_default(),
                        value: property
                            .key
                            .as_ref()
                            .and_then(|k| element.get(k))
                            .cloned()
                            .unwrap_or(serde_json::Value::Null),
                    };
                    identity.push(item);
                    each_secret(
                        &items.properties,
                        items.required.as_deref().unwrap_or_default(),
                        element,
                        &format!("{at}[{i}]"),
                        identity,
                        visit,
                    );
                    identity.pop();
                }
            }
        }
        identity.pop();
    }
}

/// The value `identity` names in `value`: an item step takes the one item
/// whose key field holds the step's value, and no item when none or several
/// do.
fn at_identity<'a>(
    value: &'a serde_json::Value,
    identity: &[SecretStep],
) -> Option<&'a serde_json::Value> {
    identity.iter().try_fold(value, |value, step| match step {
        SecretStep::Field(name) => value.get(name),
        SecretStep::Item { key, value: wanted } => {
            if wanted.is_null() {
                return None;
            }
            let mut found = value
                .as_array()?
                .iter()
                .filter(|item| item.get(key) == Some(wanted));
            let item = found.next()?;
            found.next().is_none().then_some(item)
        }
    })
}

/// [`at_identity`], for writing.
fn at_identity_mut<'a>(
    value: &'a mut serde_json::Value,
    identity: &[SecretStep],
) -> Option<&'a mut serde_json::Value> {
    identity.iter().try_fold(value, |value, step| match step {
        SecretStep::Field(name) => value.get_mut(name),
        SecretStep::Item { key, value: wanted } => {
            if wanted.is_null() {
                return None;
            }
            let items = value.as_array_mut()?;
            let found: Vec<usize> = (0..items.len())
                .filter(|&i| items[i].get(key) == Some(wanted))
                .collect();
            match found[..] {
                [index] => items.get_mut(index),
                _ => None,
            }
        }
    })
}

/// A stored config and the refs of the secrets it holds.
#[derive(Debug, Clone, Copy, Default)]
pub struct StoredSecrets<'a> {
    pub config: Option<&'a serde_json::Value>,
    pub refs: &'a [SecretRef],
}

impl StoredSecrets<'_> {
    /// The value and ref stored for the secret at `identity`, when it holds
    /// a value.
    fn at(&self, identity: &[SecretStep]) -> Option<(&serde_json::Value, Option<&str>)> {
        let value = self
            .config
            .and_then(|stored| at_identity(stored, identity))
            .filter(|value| !unset(value))?;
        Some((value, ref_at(self.refs, identity)))
    }
}

/// Why a write's secret field is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretRefusal {
    /// It keeps a secret it never read: it sends no secret (`null`, the
    /// empty string, or nothing) where one is stored, or a ref the stored
    /// secret at the same item does not hold. `required` says whether its
    /// object requires the secret, so it is entered again, never cleared.
    NotStored { path: String, required: bool },
    /// It sends no secret, or clears the one stored, where its object
    /// requires one.
    Required(String),
}

/// What a write's secret field comes to: its ref, none, or a refusal.
enum Kept {
    Ref(String),
    Unset,
    NotStored,
    Required,
}

/// The rule for one secret field of a write, at `key` of `fields`:
///
/// - a string sets the secret, with a new ref from `mint` whatever its
///   value: a ref never says whether a value is the stored one;
/// - the ref a read showed (`{"$secret": "<ref>"}`) keeps the stored value,
///   only at the item the read showed it on and while that item still holds
///   it;
/// - `{"$clear": true}` clears it;
/// - no secret (`null`, `""`, or the field left out) is refused where a
///   secret is stored, since the writer never read it, and leaves the field
///   unset elsewhere.
///
/// A secret the object requires (`required`) can be set or kept, never
/// cleared or left without one.
fn keep(
    fields: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    identity: &[SecretStep],
    stored: StoredSecrets<'_>,
    required: bool,
    mint: &mut dyn FnMut() -> String,
) -> Kept {
    let at = stored.at(identity);
    match fields.get(key) {
        Some(marker) if clears(marker) => {
            if required {
                return Kept::Required;
            }
            fields.remove(key);
            Kept::Unset
        }
        Some(marker) if echoed(marker).is_some() => {
            let wanted = echoed(marker).map(str::to_string);
            match at {
                Some((value, Some(id))) if wanted.as_deref() == Some(id) => {
                    let (value, id) = (value.clone(), id.to_string());
                    fields.insert(key.to_string(), value);
                    Kept::Ref(id)
                }
                _ => Kept::NotStored,
            }
        }
        Some(value) if !unset(value) => Kept::Ref(mint()),
        _ => {
            fields.remove(key);
            if required {
                Kept::Required
            } else if at.is_some() {
                Kept::NotStored
            } else {
                Kept::Unset
            }
        }
    }
}

/// Restores, in a config whose secrets were withheld where the schema is
/// not at hand (a bundle's, the identities
/// [`ConfigNamespace::withhold_secrets`] returned), each secret whose ref in
/// `refs` (the bundle's) is the one `stored` (the target's) holds at the
/// same item: the same stored secret. Every other one is left unset and its
/// ref dropped from `refs`. Returns how many were left unset.
pub fn keep_withheld(
    value: &mut serde_json::Value,
    refs: &mut Vec<SecretRef>,
    stored: StoredSecrets<'_>,
    identities: &[Vec<SecretStep>],
) -> usize {
    let mut unset_count = 0;
    for identity in identities {
        let Some((SecretStep::Field(key), parent)) = identity.split_last() else {
            continue;
        };
        let restored = match (stored.at(identity), ref_at(refs, identity)) {
            (Some((value, Some(target))), Some(bundled)) if target == bundled => {
                Some(value.clone())
            }
            _ => None,
        };
        let fields = match at_identity_mut(value, parent) {
            Some(serde_json::Value::Object(fields)) => Some(fields),
            _ => None,
        };
        match (restored, fields) {
            (Some(restored), Some(fields)) => {
                fields.insert(key.clone(), restored);
            }
            (_, fields) => {
                if let Some(fields) = fields {
                    fields.remove(key);
                }
                refs.retain(|bundled| &bundled.identity != identity);
                unset_count += 1;
            }
        }
    }
    unset_count
}

/// The language a checker source of `filenames` (in stored order) compiles
/// in, by `languages` (language to the extensions of a primary file, without
/// the dot): the language of the first file whose extension (the text after
/// its last `.`) equals one of them lists, ASCII letters compared
/// case-insensitively; when several languages list it, the first of them in
/// `languages`' order, bytewise by name. `None` when no file's does. The one
/// rule for a problem's checker language: the host derives it in SQL
/// (`providers::checker_language_sql`) and the checker plugin compiles by it,
/// both pinned to this function.
pub fn checker_language<'a>(
    languages: &'a std::collections::BTreeMap<String, Vec<String>>,
    filenames: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    filenames.into_iter().find_map(|filename| {
        let (_, extension) = filename.rsplit_once('.')?;
        languages
            .iter()
            .find(|(_, extensions)| {
                extensions.iter().any(|listed| {
                    listed
                        .trim_start_matches('.')
                        .eq_ignore_ascii_case(extension)
                })
            })
            .map(|(language, _)| language.as_str())
    })
}

/// The fields of a checker source the host reads
/// (`providers::checker_language_sql`): a `files` array of
/// [`TEXT_FILE_FORMAT`] objects, each with a string `filename` and a string
/// `content`, both required, keyed by `filename`.
pub const CHECKER_SOURCE_FIELDS: (&str, &str, &str) = ("files", "filename", "content");

/// The `format` of an object property that holds one text file: a string
/// `filename` and its string `content`, both required. The settings form
/// edits an array of them as files to pick or drop, each named once when
/// the array is keyed by `filename` (`key`). Bounding the names, such as to
/// flat file names, is the schema's (`pattern`, `max_length`).
pub const TEXT_FILE_FORMAT: &str = "text-file";

impl ConfigNamespace {
    /// Why this `checker_source` namespace's schema does not declare the
    /// shape the host reads ([`CHECKER_SOURCE_FIELDS`]); `None` when it does,
    /// or when the namespace is not a checker source. A plugin is refused at
    /// load on a mismatch, so a read never meets a stored source it cannot
    /// parse.
    pub fn checker_source_mismatch(&self) -> Option<String> {
        if !self.checker_source {
            return None;
        }
        let (files, filename, content) = CHECKER_SOURCE_FIELDS;
        let Some(list) = self.properties.get(files) else {
            return Some(format!("it declares no `{files}` property"));
        };
        if list.schema_type != "array" {
            return Some(format!("`{files}` is a {}, not an array", list.schema_type));
        }
        let Some(item) = list.items.as_deref() else {
            return Some(format!("`{files}` declares no items"));
        };
        if item.schema_type != "object" {
            return Some(format!(
                "`{files}` items are {}, not objects",
                item.schema_type
            ));
        }
        if item.format.as_deref() != Some(TEXT_FILE_FORMAT) {
            return Some(format!("`{files}` items are not `{TEXT_FILE_FORMAT}`"));
        }
        if list.key.as_deref() != Some(filename) {
            return Some(format!("`{files}` is not keyed by `{filename}`"));
        }
        for field in [filename, content] {
            match item.properties.get(field) {
                Some(p) if p.schema_type == "string" => {}
                Some(p) => {
                    return Some(format!(
                        "`{files}` items' `{field}` is a {}, not a string",
                        p.schema_type
                    ));
                }
                None => return Some(format!("`{files}` items declare no `{field}`")),
            }
            if !item
                .required
                .as_ref()
                .is_some_and(|r| r.iter().any(|f| f == field))
            {
                return Some(format!("`{files}` items do not require `{field}`"));
            }
        }
        None
    }

    /// Whether judging reads this namespace (see [`Self::judging_input`]).
    pub fn is_judging_input(&self) -> bool {
        self.judging_input || self.checker_source
    }

    /// Replaces each secret field of `value` that holds a value with `null`,
    /// and returns those fields: a bundle's config, which carries no secret.
    pub fn withhold_secrets(&self, value: &mut serde_json::Value) -> Vec<SetSecret> {
        let mut set = Vec::new();
        each_secret(
            &self.properties,
            &[],
            value,
            "",
            &mut Vec::new(),
            &mut |path, identity, fields, key, _| {
                if let Some(secret) = fields.get_mut(key)
                    && !unset(secret)
                {
                    *secret = serde_json::Value::Null;
                    set.push(SetSecret {
                        path: path.to_string(),
                        identity: identity.to_vec(),
                    });
                }
            },
        );
        set
    }

    /// Replaces each secret field of `value` that holds a value with the
    /// marker of its ref in `refs` ([`SECRET_REF`]): what a read shows of a
    /// secret, that it is set, and what a write sends back to keep it. A
    /// secret with no ref shows an empty one, which keeps nothing.
    pub fn show_secrets(&self, value: &mut serde_json::Value, refs: &[SecretRef]) {
        each_secret(
            &self.properties,
            &[],
            value,
            "",
            &mut Vec::new(),
            &mut |_, identity, fields, key, _| {
                if let Some(secret) = fields.get_mut(key)
                    && !unset(secret)
                {
                    *secret = ref_marker(ref_at(refs, identity).unwrap_or_default());
                }
            },
        );
    }

    /// The refs of `value` with one for each secret it holds a value for:
    /// a stored secret's own ref in `refs`, else one from `mint`; `None`
    /// when every set secret has one already. A set secret always has a
    /// ref, so a read shows one a save sends back; a value stored before its
    /// field was secret, or before refs were kept, gets its ref here.
    pub fn ref_every_secret(
        &self,
        value: &serde_json::Value,
        refs: &[SecretRef],
        mint: &mut dyn FnMut() -> String,
    ) -> Option<Vec<SecretRef>> {
        let mut value = value.clone();
        let mut complete = Vec::new();
        let mut minted = false;
        each_secret(
            &self.properties,
            &[],
            &mut value,
            "",
            &mut Vec::new(),
            &mut |_, identity, fields, key, _| {
                if fields.get(key).is_none_or(unset) {
                    return;
                }
                let id = match ref_at(refs, identity) {
                    Some(id) if !id.is_empty() => id.to_string(),
                    _ => {
                        minted = true;
                        mint()
                    }
                };
                complete.push(SecretRef {
                    identity: identity.to_vec(),
                    id,
                });
            },
        );
        minted.then_some(complete)
    }

    /// Applies the secret rule to each secret field of a value a client
    /// writes, against what is `stored`, and returns the refs of the
    /// secrets the value holds once written, or every field refused. An
    /// item is matched by its key field, never its position, so a client
    /// that read the config writes it back unchanged whatever items it
    /// moved; a new item, or one renamed, holds no secret a read showed it.
    ///
    /// A string sets a secret, with a new ref from `mint` whatever its value;
    /// the ref a read showed
    /// (`{"$secret": "<ref>"}`, [`SECRET_REF`]) keeps the stored value at
    /// that item while the item still holds it; `{"$clear": true}`
    /// ([`CLEAR_SECRET`]) clears it; no secret (`null`, `""`, or the field
    /// left out) is refused where one is stored and leaves the field unset
    /// elsewhere. A secret its object requires is never cleared or left
    /// without one.
    pub fn keep_secrets(
        &self,
        value: &mut serde_json::Value,
        stored: StoredSecrets<'_>,
        mint: &mut dyn FnMut() -> String,
    ) -> Result<Vec<SecretRef>, Vec<SecretRefusal>> {
        let mut refused = Vec::new();
        let mut refs = Vec::new();
        each_secret(
            &self.properties,
            &[],
            value,
            "",
            &mut Vec::new(),
            &mut |path, identity, fields, key, required| match keep(
                fields, key, identity, stored, required, mint,
            ) {
                Kept::Ref(id) => refs.push(SecretRef {
                    identity: identity.to_vec(),
                    id,
                }),
                Kept::Unset => {}
                Kept::NotStored => refused.push(SecretRefusal::NotStored {
                    path: path.to_string(),
                    required,
                }),
                Kept::Required => refused.push(SecretRefusal::Required(path.to_string())),
            },
        );
        if refused.is_empty() {
            Ok(refs)
        } else {
            Err(refused)
        }
    }

    /// The config with nothing stored: every default the schema declares.
    pub fn defaults(&self) -> serde_json::Value {
        self.resolve(None)
    }

    /// The config a plugin reads: `stored` with every default the schema
    /// declares filled in where `stored` leaves the field out, inside nested
    /// objects and array items too.
    pub fn resolve(&self, stored: Option<&serde_json::Value>) -> serde_json::Value {
        let mut fields = match stored {
            Some(serde_json::Value::Object(fields)) => fields.clone(),
            Some(other) => return other.clone(),
            None => serde_json::Map::new(),
        };
        fill_defaults(&self.properties, &mut fields);
        serde_json::Value::Object(fields)
    }

    pub fn to_json_schema(&self) -> serde_json::Value {
        let mut schema = serde_json::Map::new();
        schema.insert("type".into(), "object".into());
        if let Some(ref title) = self.title {
            schema.insert("title".into(), title.clone().into());
        }
        if let Some(ref desc) = self.description {
            schema.insert("description".into(), desc.clone().into());
        }
        if !self.properties.is_empty() {
            let mut props = serde_json::Map::new();
            for (name, prop) in &self.properties {
                props.insert(name.clone(), prop.to_json_schema());
            }
            schema.insert("properties".into(), props.into());
            schema.insert("additionalProperties".into(), false.into());
        }
        schema.into()
    }
}

fn fill_defaults(
    properties: &HashMap<String, SchemaProperty>,
    fields: &mut serde_json::Map<String, serde_json::Value>,
) {
    for (name, prop) in properties {
        match fields.get_mut(name) {
            Some(value) => fill_value(prop, value),
            None => {
                if let Some(mut default) = prop.default_value() {
                    fill_value(prop, &mut default);
                    fields.insert(name.clone(), default);
                }
            }
        }
    }
}

fn fill_value(prop: &SchemaProperty, value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(fields) => fill_defaults(&prop.properties, fields),
        serde_json::Value::Array(items) => {
            if let Some(item) = &prop.items {
                for v in items {
                    fill_value(item, v);
                }
            }
        }
        _ => {}
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct SchemaProperty {
    #[serde(rename = "type")]
    pub schema_type: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub default: Option<serde_json::Value>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub min_length: Option<u32>,
    pub max_length: Option<u32>,
    pub pattern: Option<String>,
    pub format: Option<String>,
    #[serde(rename = "enum")]
    pub enum_values: Option<Vec<serde_json::Value>>,
    /// What each `enum` value reads as, in its order: the option's title in
    /// the settings form, which the plugin's pack translates. The JSON
    /// schema carries it as `x-enum-titles`.
    #[serde(default)]
    pub enum_titles: Option<Vec<String>>,
    pub items: Option<Box<SchemaProperty>>,
    #[serde(default)]
    pub properties: HashMap<String, SchemaProperty>,
    pub required: Option<Vec<String>>,
    pub additional_properties: Option<bool>,
    pub step: Option<f64>,
    pub precision: Option<u32>,
    pub unit: Option<String>,
    pub span: Option<u8>,
    /// The field holds a secret, such as a credential: the host never sends
    /// its value back on any read, only its ref, and keeps the stored value
    /// only for a write that sends that ref back (see
    /// [`ConfigNamespace::show_secrets`], [`ConfigNamespace::keep_secrets`]).
    /// The JSON schema marks it `writeOnly`.
    #[serde(default)]
    pub secret: bool,
    /// For an array of objects: the field of its items that names each one
    /// (a station's `name`). An array whose items hold a secret declares it,
    /// so a secret belongs to the item it was set on whatever its position.
    /// The JSON schema carries it as `x-key`.
    pub key: Option<String>,
}

impl SchemaProperty {
    /// Whether this property, or anything inside it, is a secret field.
    pub fn holds_secret(&self) -> bool {
        self.secret
            || self.properties.values().any(SchemaProperty::holds_secret)
            || self
                .items
                .as_ref()
                .is_some_and(|items| items.holds_secret())
    }

    pub fn default_value(&self) -> Option<serde_json::Value> {
        if let Some(ref d) = self.default {
            return Some(d.clone());
        }
        if self.schema_type == "object" && !self.properties.is_empty() {
            let mut obj = serde_json::Map::new();
            for (key, prop) in &self.properties {
                if let Some(val) = prop.default_value() {
                    obj.insert(key.clone(), val);
                }
            }
            if !obj.is_empty() {
                return Some(serde_json::Value::Object(obj));
            }
        }
        None
    }

    pub fn to_json_schema(&self) -> serde_json::Value {
        let mut schema = serde_json::Map::new();
        schema.insert("type".into(), self.schema_type.clone().into());

        if let Some(ref v) = self.title {
            schema.insert("title".into(), v.clone().into());
        }
        if let Some(ref v) = self.description {
            schema.insert("description".into(), v.clone().into());
        }
        if let Some(ref v) = self.default {
            schema.insert("default".into(), v.clone());
        }
        if let Some(v) = self.min {
            schema.insert("minimum".into(), v.into());
        }
        if let Some(v) = self.max {
            schema.insert("maximum".into(), v.into());
        }
        if let Some(v) = self.min_length {
            schema.insert("minLength".into(), v.into());
        }
        if let Some(v) = self.max_length {
            schema.insert("maxLength".into(), v.into());
        }
        if let Some(ref v) = self.pattern {
            schema.insert("pattern".into(), v.clone().into());
        }
        if let Some(ref v) = self.format {
            schema.insert("format".into(), v.clone().into());
        }
        if let Some(ref v) = self.enum_values {
            schema.insert("enum".into(), v.clone().into());
        }
        if let Some(ref v) = self.items {
            schema.insert("items".into(), v.to_json_schema());
        }
        if !self.properties.is_empty() {
            let mut props = serde_json::Map::new();
            for (name, prop) in &self.properties {
                props.insert(name.clone(), prop.to_json_schema());
            }
            schema.insert("properties".into(), props.into());
        }
        if let Some(ref v) = self.required {
            schema.insert("required".into(), v.clone().into());
        }
        // The host rejects undeclared fields of an object that declares its
        // fields, unless it opts into additional ones.
        match self.additional_properties {
            Some(v) => {
                schema.insert("additionalProperties".into(), v.into());
            }
            None if !self.properties.is_empty() => {
                schema.insert("additionalProperties".into(), false.into());
            }
            None => {}
        }
        if let Some(v) = self.step {
            schema.insert("multipleOf".into(), v.into());
        }
        if self.secret {
            schema.insert("writeOnly".into(), true.into());
        }
        if let Some(key) = &self.key {
            schema.insert("x-key".into(), key.clone().into());
        }
        if let Some(titles) = &self.enum_titles {
            schema.insert("x-enum-titles".into(), titles.clone().into());
        }
        if let Some(v) = self.precision {
            schema.insert("x-precision".into(), v.into());
        }
        if let Some(ref v) = self.unit {
            schema.insert("x-unit".into(), v.clone().into());
        }
        if let Some(v) = self.span {
            schema.insert("x-span".into(), v.into());
        }

        schema.into()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_package_glob_matches_within_and_across_segments() {
        assert!(glob_matches("problem.xml", "problem.xml"));
        assert!(!glob_matches("problem.xml", "a/problem.xml"));
        assert!(glob_matches("files/*.cpp", "files/check.cpp"));
        assert!(!glob_matches("files/*.cpp", "files/sub/check.cpp"));
        assert!(glob_matches(
            "statements/**",
            "statements/english/problem.tex"
        ));
        assert!(glob_matches(
            "statements/**/*.tex",
            "statements/english/problem.tex"
        ));
        assert!(glob_matches("**/*.tex", "problem.tex"));
        assert!(glob_matches("*", "anything"));
        assert!(!glob_matches("*.yaml", "data/x.yaml"));
        assert!(glob_matches(
            "problem_statement/problem.*.md",
            "problem_statement/problem.en.md"
        ));
        assert!(glob_matches("测*", "测试"));
    }

    fn shared_route(shared: &str) -> ServerRouteConfig {
        toml::from_str(&format!(
            "method = \"GET\"\npath = \"/board\"\nhandler = \"board\"\nshared = {shared}"
        ))
        .expect("a route")
    }

    /// A shared read names the query parameters its handler reads, each
    /// once; with none named it reads none.
    #[test]
    fn a_shared_read_declares_the_query_parameters_it_reads() {
        let declared = shared_route("{ max_age_ms = 1000, query = [\"page\"] }");
        assert_eq!(declared.shared().unwrap().unwrap().query, ["page"]);
        let none = shared_route("{ max_age_ms = 1000 }");
        assert!(none.shared().unwrap().unwrap().query.is_empty());
        for bad in [
            "{ max_age_ms = 1000, query = [\"\"] }",
            "{ max_age_ms = 1000, query = [\"a\", \"a\"] }",
            "{ max_age_ms = 1000, query = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\", \"h\", \"i\"] }",
        ] {
            assert!(shared_route(bad).shared().is_err(), "{bad}");
        }
    }

    /// A listed route is a GET route that names its fields, and its
    /// handler never reads the parameters the host pages with.
    #[test]
    fn a_listed_route_names_its_rows_and_leaves_paging_to_the_host() {
        let route = |method: &str, rest: &str| -> ServerRouteConfig {
            toml::from_str(&format!(
                "method = \"{method}\"\npath = \"/board\"\nhandler = \"board\"\n{rest}"
            ))
            .expect("a route")
        };
        let listed = route(
            "GET",
            "list = { field = \"rows\", key = \"user_id\", search = [\"username\"] }",
        );
        assert_eq!(
            listed.list().unwrap(),
            Some(RouteList {
                field: "rows".into(),
                key: "user_id".into(),
                search: vec!["username".into()],
            })
        );
        assert_eq!(route("GET", "").list().unwrap(), None);
        for (method, bad) in [
            ("POST", "list = { field = \"rows\", key = \"id\" }"),
            ("GET", "list = { field = \"\", key = \"id\" }"),
            (
                "GET",
                "list = { field = \"rows\", key = \"id\", search = [\"\"] }",
            ),
            (
                "GET",
                "list = { field = \"rows\", key = \"id\" }\nshared = { max_age_ms = 1, query = [\"page\"] }",
            ),
        ] {
            assert!(route(method, bad).list().is_err(), "{method} {bad}");
        }
    }

    use super::*;
    use serde_json::json;

    /// A namespace like print's: stations, each with a secret token.
    fn stations() -> ConfigNamespace {
        toml::from_str(
            r#"
            scopes = ["plugin"]
            [properties.banner]
            type = "string"
            [properties.stations]
            type = "array"
            key = "name"
            [properties.stations.items]
            type = "object"
            [properties.stations.items.properties.name]
            type = "string"
            [properties.stations.items.properties.token]
            type = "string"
            secret = true
            "#,
        )
        .expect("namespace")
    }

    #[test]
    fn a_bundle_withholds_each_set_secret_and_names_it() {
        let mut value = json!({
            "banner": "b",
            "stations": [{"name": "a", "token": "s1"}, {"name": "b", "token": ""}],
        });
        let set = stations().withhold_secrets(&mut value);
        assert_eq!(
            set,
            [SetSecret {
                path: "stations[0].token".into(),
                identity: identity("a"),
            }]
        );
        assert_eq!(
            value,
            json!({
                "banner": "b",
                "stations": [{"name": "a", "token": null}, {"name": "b", "token": ""}],
            })
        );
    }

    /// The identity of station `name`'s token.
    fn identity(name: &str) -> Vec<SecretStep> {
        vec![
            SecretStep::Field("stations".into()),
            SecretStep::Item {
                key: "name".into(),
                value: json!(name),
            },
            SecretStep::Field("token".into()),
        ]
    }

    fn secret_ref(name: &str, id: &str) -> SecretRef {
        SecretRef {
            identity: identity(name),
            id: id.into(),
        }
    }

    /// Two stations stored, alpha with token A (ref ra) and beta with token
    /// B (ref rb).
    fn stored_pair() -> (serde_json::Value, Vec<SecretRef>) {
        (
            json!({"stations": [{"name": "alpha", "token": "A"}, {"name": "beta", "token": "B"}]}),
            vec![secret_ref("alpha", "ra"), secret_ref("beta", "rb")],
        )
    }

    fn write_to(
        ns: &ConfigNamespace,
        write: serde_json::Value,
        stored: Option<&(serde_json::Value, Vec<SecretRef>)>,
    ) -> Result<(serde_json::Value, Vec<SecretRef>), Vec<SecretRefusal>> {
        let mut write = write;
        let stored = stored.map_or_else(StoredSecrets::default, |(config, refs)| StoredSecrets {
            config: Some(config),
            refs,
        });
        let mut minted = 0;
        let mut mint = || {
            minted += 1;
            format!("new{minted}")
        };
        ns.keep_secrets(&mut write, stored, &mut mint)
            .map(|refs| (write, refs))
    }

    fn kept(
        write: serde_json::Value,
    ) -> Result<(serde_json::Value, Vec<SecretRef>), Vec<SecretRefusal>> {
        write_to(&stations(), write, Some(&stored_pair()))
    }

    #[test]
    fn every_set_secret_gets_a_ref_and_one_that_has_its_own_keeps_it() {
        let (config, _) = stored_pair();
        let mut minted = 0;
        let mut mint = || {
            minted += 1;
            format!("new{minted}")
        };
        assert_eq!(
            stations().ref_every_secret(&config, &[secret_ref("beta", "rb")], &mut mint),
            Some(vec![secret_ref("alpha", "new1"), secret_ref("beta", "rb")]),
            "a secret stored without a ref gets one"
        );
        let (config, refs) = stored_pair();
        assert_eq!(
            stations().ref_every_secret(&config, &refs, &mut mint),
            None,
            "nothing to mint"
        );
    }

    #[test]
    fn a_read_shows_each_set_secret_as_its_ref() {
        let (mut value, refs) = stored_pair();
        value["stations"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "gamma", "token": "G"}));
        stations().show_secrets(&mut value, &refs);
        assert_eq!(
            value,
            json!({"stations": [
                {"name": "alpha", "token": {"$secret": "ra"}},
                {"name": "beta", "token": {"$secret": "rb"}},
                {"name": "gamma", "token": {"$secret": ""}},
            ]}),
            "a secret with no ref shows one that keeps nothing"
        );
    }

    #[test]
    fn a_write_that_echoes_a_ref_keeps_that_items_secret_wherever_it_moved() {
        assert_eq!(
            kept(json!({"stations": [
                {"name": "new", "token": "N"},
                {"name": "beta", "token": {"$secret": "rb"}},
                {"name": "alpha", "token": {"$secret": "ra"}},
            ]})),
            Ok((
                json!({"stations": [
                    {"name": "new", "token": "N"},
                    {"name": "beta", "token": "B"},
                    {"name": "alpha", "token": "A"},
                ]}),
                vec![
                    secret_ref("new", "new1"),
                    secret_ref("beta", "rb"),
                    secret_ref("alpha", "ra"),
                ]
            ))
        );
    }

    #[test]
    fn a_deleted_item_takes_its_secret_with_it() {
        assert_eq!(
            kept(json!({"stations": [{"name": "beta", "token": {"$secret": "rb"}}]})),
            Ok((
                json!({"stations": [{"name": "beta", "token": "B"}]}),
                vec![secret_ref("beta", "rb")]
            ))
        );
    }

    #[test]
    fn a_write_that_never_read_a_stored_secret_keeps_none() {
        for (what, token) in [
            ("null", Some(json!(null))),
            ("the empty string", Some(json!(""))),
            ("left out", None),
            ("another item's ref", Some(json!({"$secret": "rb"}))),
            ("an unknown ref", Some(json!({"$secret": "forged"}))),
        ] {
            let mut alpha = json!({"name": "alpha"});
            if let Some(token) = token {
                alpha["token"] = token;
            }
            assert_eq!(
                kept(json!({"stations": [alpha]})),
                Err(vec![SecretRefusal::NotStored {
                    path: "stations[0].token".into(),
                    required: false,
                }]),
                "{what}: a station deleted and added again by name has no secret to keep"
            );
        }
    }

    #[test]
    fn a_ref_keeps_nothing_on_an_item_renamed_since_the_read() {
        assert_eq!(
            kept(json!({"stations": [{"name": "renamed", "token": {"$secret": "ra"}}]})),
            Err(vec![SecretRefusal::NotStored {
                path: "stations[0].token".into(),
                required: false,
            }])
        );
    }

    #[test]
    fn no_secret_where_none_is_stored_leaves_the_field_unset() {
        assert_eq!(
            kept(json!({"stations": [{"name": "new", "token": null}, {"name": "other"}]})),
            Ok((
                json!({"stations": [{"name": "new"}, {"name": "other"}]}),
                vec![]
            ))
        );
    }

    /// A ref says nothing of the value: writing the stored value again gets
    /// a new ref like any other, so no write can test a guess by the ref.
    #[test]
    fn every_string_a_write_sends_gets_a_new_ref_its_value_aside() {
        assert_eq!(
            kept(json!({"stations": [
                {"name": "alpha", "token": "A"},
                {"name": "beta", "token": "B2"},
            ]})),
            Ok((
                json!({"stations": [
                    {"name": "alpha", "token": "A"},
                    {"name": "beta", "token": "B2"},
                ]}),
                vec![secret_ref("alpha", "new1"), secret_ref("beta", "new2")]
            ))
        );
    }

    #[test]
    fn the_clear_marker_clears_a_secret() {
        assert_eq!(
            kept(json!({"stations": [
                {"name": "alpha", "token": {"$clear": true}},
                {"name": "beta", "token": {"$secret": "rb"}},
            ]})),
            Ok((
                json!({"stations": [{"name": "alpha"}, {"name": "beta", "token": "B"}]}),
                vec![secret_ref("beta", "rb")]
            ))
        );
        let (extra, _) = kept(json!({"stations": [
            {"name": "alpha", "token": {"$clear": true, "x": 1}},
        ]}))
        .expect("only the exact marker clears; the schema check refuses the rest");
        assert_eq!(
            extra["stations"][0]["token"],
            json!({"$clear": true, "x": 1})
        );
    }

    #[test]
    fn a_secret_its_item_requires_is_never_cleared_or_left_out() {
        let mut ns = stations();
        ns.properties
            .get_mut("stations")
            .and_then(|stations| stations.items.as_mut())
            .expect("items")
            .required = Some(vec!["name".into(), "token".into()]);
        for (what, token) in [
            ("cleared", Some(json!({"$clear": true}))),
            ("null", Some(json!(null))),
            ("left out", None),
        ] {
            for stored in [Some(&stored_pair()), None] {
                let mut alpha = json!({"name": "alpha"});
                if let Some(token) = token.clone() {
                    alpha["token"] = token;
                }
                assert_eq!(
                    write_to(&ns, json!({"stations": [alpha]}), stored),
                    Err(vec![SecretRefusal::Required("stations[0].token".into())]),
                    "{what}, stored: {}",
                    stored.is_some()
                );
            }
        }
    }

    #[test]
    fn a_bundle_keeps_the_targets_secret_only_where_it_holds_the_bundles_ref() {
        let mut exported = json!({"stations": [
            {"name": "alpha", "token": "source-A"},
            {"name": "beta", "token": "source-B"},
            {"name": "gamma", "token": "source-G"},
        ]});
        let identities: Vec<_> = stations()
            .withhold_secrets(&mut exported)
            .into_iter()
            .map(|set| set.identity)
            .collect();
        let mut bundled = vec![
            secret_ref("alpha", "ra"),
            secret_ref("beta", "rotated"),
            secret_ref("gamma", "rg"),
        ];
        let (target, target_refs) = stored_pair();
        let unset = keep_withheld(
            &mut exported,
            &mut bundled,
            StoredSecrets {
                config: Some(&target),
                refs: &target_refs,
            },
            &identities,
        );
        assert_eq!(
            exported,
            json!({"stations": [
                {"name": "alpha", "token": "A"},
                {"name": "beta"},
                {"name": "gamma"},
            ]}),
            "alpha's ref is the target's; beta's secret was set again since; \
             the target holds no gamma"
        );
        assert_eq!(bundled, vec![secret_ref("alpha", "ra")]);
        assert_eq!(unset, 2);
    }

    fn route(extra: &str) -> Result<RouteAccess, String> {
        let toml_str = format!(
            "method = \"GET\"\npath = \"/contests/{{contest_id}}/problems/{{problem_id}}\"\nhandler = \"h\"\n{extra}"
        );
        let route: ServerRouteConfig = toml::from_str(&toml_str).map_err(|e| e.to_string())?;
        route.access()
    }

    #[test]
    fn route_without_access_keys_needs_a_signed_in_caller() {
        assert_eq!(
            route(""),
            Ok(RouteAccess::SignedIn {
                permission: None,
                target: RouteTarget::Nothing
            })
        );
    }

    #[test]
    fn route_names_its_contest_and_problem_by_path_parameter() {
        assert_eq!(
            route(
                "access = \"participant\"\ncontest = \"{contest_id}\"\nproblem = \"{problem_id}\"\ncontest_type = \"beta\""
            ),
            Ok(RouteAccess::SignedIn {
                permission: None,
                target: RouteTarget::Contest(ContestTarget {
                    contest: "contest_id".into(),
                    problem: Some("problem_id".into()),
                    contest_type: Some("beta".into()),
                    participant: true,
                }),
            })
        );
        assert_eq!(
            route("problem = \"{problem_id}\""),
            Ok(RouteAccess::SignedIn {
                permission: None,
                target: RouteTarget::Problem {
                    problem: "problem_id".into()
                },
            })
        );
    }

    #[test]
    fn route_keys_the_host_cannot_enforce_are_refused() {
        for extra in [
            "contest = \"contest_id\"",
            "contest = \"{cid}\"",
            "contest_type = \"beta\"",
            "access = \"participant\"",
            "access = \"public\"\ncontest = \"{contest_id}\"",
            "access = \"public\"\nproblem = \"{problem_id}\"",
            "access = \"public\"\npermission = \"contest:manage\"",
            "acess = \"public\"",
            "access = \"anyone\"",
        ] {
            assert!(route(extra).is_err(), "accepted: {extra}");
        }
        assert_eq!(route("access = \"public\""), Ok(RouteAccess::Public));
    }

    #[test]
    fn spectator_route_names_one_contest_and_only_reads() {
        assert_eq!(
            route("access = \"spectator\"\ncontest = \"{contest_id}\"\ncontest_type = \"beta\""),
            Ok(RouteAccess::Spectator {
                contest: "contest_id".into(),
                contest_type: Some("beta".into()),
            })
        );
        for extra in [
            "access = \"spectator\"",
            "access = \"spectator\"\nproblem = \"{problem_id}\"",
            "access = \"spectator\"\ncontest = \"{contest_id}\"\nproblem = \"{problem_id}\"",
            "access = \"spectator\"\ncontest = \"{contest_id}\"\npermission = \"contest:manage\"",
        ] {
            assert!(route(extra).is_err(), "accepted: {extra}");
        }
        let post: ServerRouteConfig = toml::from_str(
            "method = \"POST\"\npath = \"/contests/{contest_id}/x\"\nhandler = \"h\"\naccess = \"spectator\"\ncontest = \"{contest_id}\"",
        )
        .unwrap();
        assert!(post.access().is_err(), "a spectator route only reads");
    }

    #[test]
    fn a_route_reads_results_held_only_naming_a_contest_and_sharing_nothing() {
        let route = |extra: &str| -> ServerRouteConfig {
            toml::from_str(&format!(
                "method = \"GET\"\npath = \"/contests/{{contest_id}}/x\"\nhandler = \"x\"\n{extra}"
            ))
            .unwrap()
        };
        assert!(
            route("contest = \"{contest_id}\"\nresults_held = true")
                .access()
                .is_ok()
        );
        assert_eq!(
            route("results_held = true").access().unwrap_err(),
            "results_held needs contest"
        );
        let shared = route(
            "contest = \"{contest_id}\"\nresults_held = true\nshared = { max_age_ms = 1000 }",
        );
        assert!(shared.access().unwrap_err().contains("shared route"));
        assert!(!route("contest = \"{contest_id}\"").results_held);
    }

    #[test]
    fn a_feed_names_one_of_the_plugins_get_routes_that_names_a_contest() {
        let server = |feeds: &str| -> Result<Vec<String>, String> {
            let config: ServerConfig = toml::from_str(&format!(
                "entry = \"x.wasm\"\n\
                 [[routes]]\nmethod = \"GET\"\npath = \"/c/{{cid}}/d\"\nhandler = \"h\"\n\
                 access = \"spectator\"\ncontest = \"{{cid}}\"\n\
                 [[routes]]\nmethod = \"POST\"\npath = \"/c/{{cid}}/p\"\nhandler = \"h\"\n\
                 contest = \"{{cid}}\"\n\
                 [[routes]]\nmethod = \"GET\"\npath = \"/plain\"\nhandler = \"h\"\n{feeds}"
            ))
            .map_err(|e| e.to_string())?;
            config.feed_contest_params()
        };
        let feed = |kind: &str, route: &str, label: &str| {
            format!("[[feeds]]\nkind = \"{kind}\"\nroute = \"{route}\"\nlabel = \"{label}\"\n")
        };
        assert_eq!(server(""), Ok(vec![]));
        assert_eq!(
            server(&feed("deliveries", "/c/{cid}/d", "b.feed")),
            Ok(vec!["cid".to_string()])
        );
        for bad in [
            feed("Deliveries", "/c/{cid}/d", "b.feed"),
            feed("", "/c/{cid}/d", "b.feed"),
            feed("deliveries", "/c/{cid}/d", " "),
            // Not a route, not a GET route, or a route that names no contest.
            feed("deliveries", "/c/{cid}/x", "b.feed"),
            feed("deliveries", "/c/{cid}/p", "b.feed"),
            feed("deliveries", "/plain", "b.feed"),
        ] {
            assert!(server(&bad).is_err(), "accepted: {bad}");
        }
    }

    #[test]
    fn broadcast_route_names_one_contest_its_scopes_and_limits() {
        use crate::types::BroadcastScope;
        let broadcast = |extra: &str| {
            let route: ServerRouteConfig = toml::from_str(&format!(
                "method = \"POST\"\npath = \"/contests/{{contest_id}}/x\"\nhandler = \"h\"\n\
                 access = \"broadcast\"\ncontest = \"{{contest_id}}\"\n{extra}"
            ))
            .map_err(|e| e.to_string())?;
            route.access()
        };
        let limits = "limits = { max_body_bytes = 8192, per_second = 10 }";
        assert_eq!(
            broadcast(&format!("scopes = [\"director\"]\n{limits}")),
            Ok(RouteAccess::Broadcast {
                contest: "contest_id".into(),
                contest_type: None,
                scopes: vec![BroadcastScope::Director],
                limits: RouteLimits {
                    max_body_bytes: 8192,
                    per_second: 10,
                },
            })
        );
        for extra in [
            // No scopes, or none named.
            limits.to_string(),
            format!("scopes = []\n{limits}"),
            // No limits, or limits out of range.
            "scopes = [\"director\"]".to_string(),
            "scopes = [\"director\"]\nlimits = { max_body_bytes = 0, per_second = 10 }".to_string(),
            "scopes = [\"director\"]\nlimits = { max_body_bytes = 2000000, per_second = 10 }"
                .to_string(),
            "scopes = [\"director\"]\nlimits = { max_body_bytes = 8192, per_second = 0 }"
                .to_string(),
            "scopes = [\"director\"]\nlimits = { max_body_bytes = 8192, per_second = 101 }"
                .to_string(),
            "scopes = [\"staff\"]\nlimits = { max_body_bytes = 8192, per_second = 10 }".to_string(),
            // A problem or a permission.
            format!("scopes = [\"director\"]\n{limits}\nproblem = \"{{contest_id}}\""),
            format!("scopes = [\"director\"]\n{limits}\npermission = \"contest:manage\""),
        ] {
            assert!(broadcast(&extra).is_err(), "accepted: {extra}");
        }
        let no_contest: ServerRouteConfig = toml::from_str(&format!(
            "method = \"POST\"\npath = \"/x\"\nhandler = \"h\"\naccess = \"broadcast\"\n\
             scopes = [\"director\"]\n{limits}"
        ))
        .unwrap();
        assert!(no_contest.access().is_err());
        // Only a broadcast route declares scopes or limits.
        for extra in [
            "access = \"spectator\"\ncontest = \"{contest_id}\"\nscopes = [\"director\"]",
            "access = \"public\"\nlimits = { max_body_bytes = 8192, per_second = 10 }",
        ] {
            assert!(route(extra).is_err(), "accepted: {extra}");
        }
    }

    #[test]
    fn parse_manifest_with_inline_config_schema() {
        let toml_str = r#"
            name = "test-plugin"
            version = "1.0.0"

            [config.my-ns]
            description = "Test config"
            scopes = ["plugin", "problem"]

            [config.my-ns.properties.timeout]
            type = "number"
            title = "Timeout"
            default = 30.0
            min = 0.0
            max = 300.0
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        assert_eq!(manifest.config.len(), 1);

        let ns = &manifest.config["my-ns"];
        assert_eq!(ns.description.as_deref(), Some("Test config"));
        assert_eq!(ns.scopes, vec![ConfigScope::Plugin, ConfigScope::Problem]);
        assert_eq!(ns.properties.len(), 1);

        let prop = &ns.properties["timeout"];
        assert_eq!(prop.schema_type, "number");
        assert_eq!(prop.title.as_deref(), Some("Timeout"));
        assert_eq!(prop.default, Some(json!(30.0)));
        assert_eq!(prop.min, Some(0.0));
        assert_eq!(prop.max, Some(300.0));
    }

    /// `[bundle]` is read only by release packaging (release/lib/plugins.sh).
    /// The host must keep accepting it, or every plugin that declares how it
    /// ships would fail to load.
    #[test]
    fn parse_manifest_with_bundle_section() {
        let toml_str = r#"
            name = "test-plugin"
            version = "1.0.0"

            [bundle]
            mode = "optional"
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        assert_eq!(manifest.name, "test-plugin");
    }

    #[test]
    fn parse_manifest_without_config() {
        let toml_str = r#"
            name = "test-plugin"
            version = "1.0.0"
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        assert!(manifest.config.is_empty());
    }

    #[test]
    fn schema_property_to_json_schema_basic() {
        let prop = SchemaProperty {
            schema_type: "string".into(),
            title: Some("Name".into()),
            description: Some("A name field".into()),
            default: Some(json!("hello")),
            min: None,
            max: None,
            min_length: Some(1),
            max_length: Some(100),
            pattern: Some("^[a-z]+$".into()),
            format: None,
            enum_values: None,
            enum_titles: None,
            items: None,
            properties: HashMap::new(),
            required: None,
            additional_properties: None,
            step: None,
            precision: None,
            unit: None,
            span: None,
            secret: false,
            key: None,
        };

        let schema = prop.to_json_schema();
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["title"], "Name");
        assert_eq!(schema["description"], "A name field");
        assert_eq!(schema["default"], "hello");
        assert_eq!(schema["minLength"], 1);
        assert_eq!(schema["maxLength"], 100);
        assert_eq!(schema["pattern"], "^[a-z]+$");
    }

    #[test]
    fn schema_property_to_json_schema_nested_object() {
        let toml_str = r#"
            name = "test-plugin"
            version = "1.0.0"

            [config.settings]
            description = "Settings"
            scopes = ["plugin"]

            [config.settings.properties.compiler]
            type = "object"
            title = "Compiler"
            required = ["path"]

            [config.settings.properties.compiler.properties.path]
            type = "string"
            default = "/usr/bin/gcc"

            [config.settings.properties.compiler.properties.flags]
            type = "array"
            default = ["-O2"]
            items = { type = "string" }
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        let ns = &manifest.config["settings"];
        let schema = ns.to_json_schema();

        assert_eq!(schema["type"], "object");
        let compiler = &schema["properties"]["compiler"];
        assert_eq!(compiler["type"], "object");
        assert_eq!(compiler["required"], json!(["path"]));

        let path_prop = &compiler["properties"]["path"];
        assert_eq!(path_prop["type"], "string");
        assert_eq!(path_prop["default"], "/usr/bin/gcc");

        let flags_prop = &compiler["properties"]["flags"];
        assert_eq!(flags_prop["type"], "array");
        assert_eq!(flags_prop["default"], json!(["-O2"]));
        assert_eq!(flags_prop["items"]["type"], "string");
    }

    #[test]
    fn schema_property_to_json_schema_enum_values() {
        let prop = SchemaProperty {
            schema_type: "string".into(),
            title: Some("Mode".into()),
            description: None,
            default: Some(json!("fast")),
            min: None,
            max: None,
            min_length: None,
            max_length: None,
            pattern: None,
            format: None,
            enum_values: Some(vec![json!("fast"), json!("slow"), json!("balanced")]),
            enum_titles: None,
            items: None,
            properties: HashMap::new(),
            required: None,
            additional_properties: None,
            step: None,
            precision: None,
            unit: None,
            span: None,
            secret: false,
            key: None,
        };

        let schema = prop.to_json_schema();
        assert_eq!(schema["enum"], json!(["fast", "slow", "balanced"]));
    }

    #[test]
    fn schema_property_minimal_produces_minimal_schema() {
        let toml_str = r#"
            type = "string"
        "#;

        let prop: SchemaProperty = toml::from_str(toml_str).unwrap();
        let schema = prop.to_json_schema();

        let obj = schema.as_object().unwrap();
        assert_eq!(obj.len(), 1);
        assert_eq!(obj["type"], "string");
    }

    #[test]
    fn config_namespace_defaults_collects_property_defaults() {
        let toml_str = r#"
            name = "test"
            version = "1.0.0"

            [config.gamma]
            scopes = ["problem"]

            [config.gamma.properties.cooldown_seconds]
            type = "integer"
            default = 60

            [config.gamma.properties.enabled]
            type = "boolean"
            default = true

            [config.gamma.properties.label]
            type = "string"
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        let defaults = manifest.config["gamma"].defaults();

        assert_eq!(defaults["cooldown_seconds"], 60);
        assert_eq!(defaults["enabled"], true);
        assert!(defaults.get("label").is_none());
    }

    #[test]
    fn config_namespace_defaults_recurses_into_nested_objects() {
        let toml_str = r#"
            name = "test"
            version = "1.0.0"

            [config.testlib]
            scopes = ["plugin"]

            [config.testlib.properties.compile_time_limit_s]
            type = "number"
            default = 10.0

            [config.testlib.properties.cpp]
            type = "object"

            [config.testlib.properties.cpp.properties.compiler]
            type = "string"
            default = "/usr/bin/g++"

            [config.testlib.properties.cpp.properties.flags]
            type = "array"
            default = ["-O2", "-std=c++17"]
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        let defaults = manifest.config["testlib"].defaults();

        assert_eq!(defaults["compile_time_limit_s"], 10.0);
        assert_eq!(defaults["cpp"]["compiler"], "/usr/bin/g++");
        assert_eq!(defaults["cpp"]["flags"], json!(["-O2", "-std=c++17"]));
    }

    #[test]
    fn config_namespace_defaults_empty_when_no_defaults() {
        let toml_str = r#"
            name = "test"
            version = "1.0.0"

            [config.bare]
            scopes = ["plugin"]

            [config.bare.properties.name]
            type = "string"
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        let defaults = manifest.config["bare"].defaults();
        assert_eq!(defaults, json!({}));
    }

    #[test]
    fn schema_property_default_value_prefers_explicit_over_recursive() {
        let toml_str = r#"
            type = "object"
            default = { key = "explicit" }

            [properties.key]
            type = "string"
            default = "recursive"
        "#;

        let prop: SchemaProperty = toml::from_str(toml_str).unwrap();
        assert_eq!(prop.default_value(), Some(json!({"key": "explicit"})));
    }

    #[test]
    fn declared_permissions_are_the_permissions_routes_require() {
        let manifest: PluginManifest = toml::from_str(
            r#"
            name = "epsilon"
            version = "0.1.0"

            [server]
            entry = "print.wasm"

            [[server.routes]]
            method = "GET"
            path = "/queue"
            handler = "queue"
            permission = "print:operate"

            [[server.routes]]
            method = "GET"
            path = "/mine"
            handler = "mine"
        "#,
        )
        .unwrap();
        assert_eq!(
            manifest.declared_permissions().collect::<Vec<_>>(),
            ["print:operate"]
        );
    }

    #[test]
    fn server_hooks_section_parses_topic_function_and_scope() {
        let toml_str = r#"
            name = "gamma"
            version = "0.1.0"

            [server]
            entry = "gamma.wasm"
            permissions = ["sql", "logger"]

            [[server.hooks]]
            topic = "before_submission"
            function = "check_cooldown"
            scope = "resource"

            [[server.hooks]]
            topic = "before_submission"
            function = "global_audit"
            scope = "global"
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        let server = manifest.server.unwrap();
        assert_eq!(server.hooks.len(), 2);

        assert_eq!(server.hooks[0].topic, "before_submission");
        assert_eq!(server.hooks[0].function, "check_cooldown");
        assert_eq!(server.hooks[0].scope, HookScope::Resource);
        assert_eq!(server.hooks[0].mode, HookMode::Blocking);

        assert_eq!(server.hooks[1].topic, "before_submission");
        assert_eq!(server.hooks[1].function, "global_audit");
        assert_eq!(server.hooks[1].scope, HookScope::Global);
        assert_eq!(server.hooks[1].mode, HookMode::Blocking);
    }

    #[test]
    fn hook_scope_defaults_to_resource_when_omitted() {
        let toml_str = r#"
            name = "test"
            version = "1.0.0"

            [server]
            entry = "test.wasm"

            [[server.hooks]]
            topic = "before_submission"
            function = "my_hook"
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        let server = manifest.server.unwrap();
        assert_eq!(server.hooks.len(), 1);
        assert_eq!(server.hooks[0].scope, HookScope::Resource);
        assert_eq!(server.hooks[0].mode, HookMode::Blocking);
    }

    #[test]
    fn manifest_without_hooks_section_has_empty_hooks_list() {
        let toml_str = r#"
            name = "test"
            version = "1.0.0"

            [server]
            entry = "test.wasm"
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        let server = manifest.server.unwrap();
        assert!(server.hooks.is_empty());
    }

    #[test]
    fn hook_mode_parses_notify_and_blocking_values() {
        let toml_str = r#"
            name = "audit"
            version = "0.1.0"

            [server]
            entry = "audit.wasm"

            [[server.hooks]]
            topic = "after_submission"
            function = "log_submission"
            scope = "resource"
            mode = "notify"

            [[server.hooks]]
            topic = "before_submission"
            function = "check_access"
            mode = "blocking"
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        let server = manifest.server.unwrap();
        assert_eq!(server.hooks.len(), 2);

        assert_eq!(server.hooks[0].topic, "after_submission");
        assert_eq!(server.hooks[0].mode, HookMode::Notify);
        assert_eq!(server.hooks[0].scope, HookScope::Resource);

        assert_eq!(server.hooks[1].topic, "before_submission");
        assert_eq!(server.hooks[1].mode, HookMode::Blocking);
    }

    #[test]
    fn hook_mode_defaults_to_blocking_when_omitted() {
        let toml_str = r#"
            name = "test"
            version = "1.0.0"

            [server]
            entry = "test.wasm"

            [[server.hooks]]
            topic = "after_judging"
            function = "on_judged"
        "#;

        let manifest: PluginManifest = toml::from_str(toml_str).unwrap();
        let server = manifest.server.unwrap();
        assert_eq!(server.hooks[0].mode, HookMode::Blocking);
    }

    #[test]
    fn parses_server_queries_section() {
        let toml = r#"
name = "t"
version = "0.1.0"

[server]
entry = "t.wasm"
permissions = ["logger"]

[[server.queries]]
topic = "visibility"
function = "decide_visibility"
"#;
        let manifest: PluginManifest = toml::from_str(toml).expect("manifest parses");
        let queries = &manifest.server.as_ref().unwrap().queries;
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].topic, "visibility");
        assert_eq!(queries[0].function, "decide_visibility");
    }

    /// A visibility query names the kinds it decides; one that names none
    /// decides every kind. Contests and clarifications are only ever read in
    /// a contest, so a query that declares deciding them outside one is
    /// refused.
    #[test]
    fn a_visibility_query_declares_the_kinds_it_decides() {
        let query = |lines: &str| {
            toml::from_str::<PluginManifest>(&format!(
                "name = \"t\"\nversion = \"0.1.0\"\n[server]\nentry = \"t.wasm\"\n\
                 [[server.queries]]\ntopic = \"visibility\"\nfunction = \"f\"\n{lines}"
            ))
            .map(|manifest| manifest.server.unwrap().queries.remove(0))
        };
        assert_eq!(
            query(r#"decides = ["submission", "clarification", "contest"]"#)
                .expect("manifest parses")
                .decides,
            [
                VisibilityKind::Submission,
                VisibilityKind::Clarification,
                VisibilityKind::Contest
            ]
        );
        assert!(query("").expect("manifest parses").decides.is_empty());
        for host in ["contest", "clarification"] {
            let refused = query(&format!("outside_contest = [\"{host}\"]"))
                .expect_err("only read in a contest")
                .to_string();
            assert!(refused.contains(host), "{refused}");
        }
    }

    #[test]
    fn manifest_without_queries_defaults_to_empty() {
        let toml = r#"
name = "t"
version = "0.1.0"

[server]
entry = "t.wasm"
permissions = ["logger"]
"#;
        let manifest: PluginManifest = toml::from_str(toml).expect("manifest parses");
        assert!(manifest.server.as_ref().unwrap().queries.is_empty());
    }

    #[test]
    fn parses_server_timers_section() {
        let toml = r#"
name = "p"
version = "0.1.0"

[server]
entry = "p.wasm"

[[server.timers]]
function = "on_timer"
"#;
        let manifest: PluginManifest = toml::from_str(toml).expect("manifest parses");
        let timers = &manifest.server.as_ref().unwrap().timers;
        assert_eq!(timers.len(), 1);
        assert_eq!(timers[0].function, "on_timer");
    }

    #[test]
    fn manifest_without_timers_defaults_to_empty() {
        let toml = r#"
name = "p"
version = "0.1.0"

[server]
entry = "p.wasm"
"#;
        let manifest: PluginManifest = toml::from_str(toml).expect("manifest parses");
        assert!(manifest.server.as_ref().unwrap().timers.is_empty());
    }
}

use crate::extractors::query::AppQuery;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::response::{IntoResponse, Response};
use broccoli_server_sdk::permissions as perm;
use common::db::DatabaseConnection;
use plugin_core::manifest::VisibilityKind;
use sea_orm::prelude::Expr;
use sea_orm::*;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tracing::instrument;

// visibility-bypass-audited: `list_clarifications`/`create_clarification`/
// `reply_clarification`/`resolve_clarification` all route contest
// reachability through `VisibilityKernel` (`Resource::Contest` below)
// BEFORE any row lookup, and every clarification they return goes through
// `render_threads`, which renders it only through the kernel's
// `fetch_visible_batch` (`visibility::host_rules::decide_clarification`) and
// masks it with `into_masked_json`. `reply_clarification`/
// `set_reply_public`/`resolve_clarification` are write paths on a single
// clarification the caller must already be the admin, author, or recipient
// of (asserted inline, since "is a party to this thread" has no
// `Resource::Clarification` read-decision equivalent) - the
// contest-reachability gate only prevents an unreachable contest's
// existing-vs-missing clarification id from being distinguishable via
// 403-vs-404; it does not replace the inline admin/author/recipient check.
// `claim_clarification` and `answer_clarifications` are staff-only writes
// (`contest:manage`, which rule 1 allows everywhere) whose results also go
// through `render_threads`. A judge assigned to problems of the contest
// (`services::judge_scope`) is staff only on the questions about those and
// the general ones: their list leaves the others out and every write on one
// is refused. `clarification_template` holds staff text no
// participant reads; its handlers require `contest:manage` before any lookup.
// `contest_problem` is read only to check a clarification's problem belongs
// to its contest. `contest_problem_judge` (who answers which problem's
// questions) and the accounts that may be assigned are staff data: the
// handlers that read or write them require `contest:manage` before any
// lookup.
// `user` here is read by `resolve_usernames`, a display helper, and by the
// recipient lookup, which accepts only an active participant. Pinned by the
// `tests/integration/visibility_matrix.rs::contest_clarification_list` suite
// and `tests/integration/clarification.rs::clarification_actions`.
use crate::entity::{
    clarification, clarification_reply, clarification_template, contest, contest_problem,
    contest_problem_judge, contest_user, user,
};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::clarification::*;
use crate::services::judge_scope::JudgeScope;
use crate::services::shared_reads::{self, Kept, Unserved};
use crate::state::AppState;
use crate::utils::contest::{
    find_contest, own_start_pending, require_contest_participant, require_contest_started,
    require_own_start,
};
use crate::utils::rate_limit;
use crate::utils::soft_delete::{SoftDeletable, find_active_child};
use crate::visibility::{Action, Resource, ResourceScope, Subject, VisibilityKernel};

/// An account's username and its display name (a contestant's team name).
struct Names {
    username: String,
    display_name: String,
}

async fn resolve_usernames(
    db: &DatabaseConnection,
    user_ids: &HashSet<i32>,
) -> Result<HashMap<i32, Names>, AppError> {
    if user_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let users: Vec<user::Model> = user::Entity::find()
        .filter(user::Column::Id.is_in(user_ids.iter().copied()))
        .all(db)
        .await?;

    Ok(users
        .into_iter()
        .map(|u| {
            let names = Names {
                username: u.username,
                display_name: u.display_name,
            };
            (u.id, names)
        })
        .collect())
}

/// `problem_id` is one of contest `contest_id`'s problems: a clarification
/// can be about a problem of its own contest only.
async fn require_contest_problem(
    db: &DatabaseConnection,
    contest_id: i32,
    problem_id: i32,
) -> Result<(), AppError> {
    contest_problem::Entity::find_by_id((contest_id, problem_id))
        .one(db)
        .await?
        .map(|_| ())
        .ok_or_else(|| AppError::NotFound("Problem not found in this contest".into()))
}

/// Whose replies a render shows beside the public ones.
#[derive(Clone, Copy)]
enum Replies<'a> {
    /// Those this caller may read: every reply for the staff, and every
    /// reply in a thread the caller asked or was sent.
    Of(&'a AuthUser),
    /// The public replies alone, as a viewer party to none of the threads
    /// reads them.
    PublicOnly,
}

/// `rows` as the caller of `kernel` is shown them, in order: each with the
/// replies `replies` names, decided and masked by the kernel, and `None`
/// where the kernel denies the row. Every clarification a handler returns is
/// rendered here, so a plugin's rule on `Resource::Clarification` holds for
/// reads and writes alike.
async fn render_threads(
    state: &AppState,
    kernel: &VisibilityKernel<'_>,
    replies: Replies<'_>,
    rows: Vec<clarification::Model>,
) -> Result<Vec<Option<serde_json::Value>>, AppError> {
    let (is_admin, caller) = match replies {
        Replies::Of(auth_user) => (
            auth_user.has_permission(perm::CONTEST_MANAGE),
            Some(auth_user.user_id),
        ),
        Replies::PublicOnly => (false, None),
    };
    let clarification_ids: Vec<i32> = rows.iter().map(|r| r.id).collect();

    let all_replies = if clarification_ids.is_empty() {
        vec![]
    } else {
        clarification_reply::Entity::find()
            .filter(clarification_reply::Column::ClarificationId.is_in(clarification_ids))
            .order_by_asc(clarification_reply::Column::CreatedAt)
            .all(&state.db)
            .await?
    };

    let mut replies_map: HashMap<i32, Vec<clarification_reply::Model>> = HashMap::new();
    let mut user_ids = HashSet::new();

    for reply in all_replies {
        user_ids.insert(reply.author_id);
        replies_map
            .entry(reply.clarification_id)
            .or_default()
            .push(reply);
    }

    for r in &rows {
        user_ids.insert(r.author_id);
        if let Some(rid) = r.recipient_id {
            user_ids.insert(rid);
        }
        if let Some(rb) = r.resolved_by {
            user_ids.insert(rb);
        }
        if let Some(cb) = r.claimed_by.filter(|_| is_admin) {
            user_ids.insert(cb);
        }
    }

    let user_map = resolve_usernames(&state.db, &user_ids).await?;

    let items: Vec<(Resource, ClarificationResponse)> = rows
        .into_iter()
        .map(|r| {
            let name_of = |uid: i32| {
                user_map
                    .get(&uid)
                    .map_or_else(|| "[Deleted]".into(), |n| n.username.clone())
            };
            let display_name_of = |uid: i32| user_map.get(&uid).map(|n| n.display_name.clone());
            let username_of = |uid: i32| user_map.get(&uid).map(|n| n.username.clone());
            // A question answered for everyone does not say who asked it, as
            // on DOMjudge, Kattis and Codeforces: another contestant sees no
            // field that names the asker. The asker and staff see it.
            // The shared render (`Replies::PublicOnly`, no caller) hides the
            // asker too: it is served to every contestant alike, whoever
            // warmed it.
            // A direct message published to everyone hides whom it was sent
            // to the same way.
            let asker = match r.clarification_type.as_str() {
                "question" => Some(r.author_id),
                "direct_message" => r.recipient_id,
                _ => None,
            };
            let hides_asker = !is_admin && caller != asker;
            let shown = |uid: i32| !(hides_asker && Some(uid) == asker);
            let author_id = shown(r.author_id).then_some(r.author_id);
            let author_name = author_id.map(name_of);
            let author_display_name = author_id.and_then(display_name_of);
            let recipient_id = r.recipient_id.filter(|&uid| shown(uid));
            let recipient_name = recipient_id.and_then(username_of);
            let recipient_display_name = recipient_id.and_then(display_name_of);
            let resolved_by = r.resolved_by.filter(|&uid| shown(uid));
            let resolved_by_name = resolved_by.and_then(username_of);
            // Which judge is answering is a staff concern: participants see
            // only whether their question is answered.
            let claimed_by = r.claimed_by.filter(|_| is_admin);
            let claimed_by_name = claimed_by.and_then(username_of);
            let claimed_at = r.claimed_at.filter(|_| is_admin);

            // The `replies` array's per-element filter stays handler-side: a
            // `FieldMask` can blank a field uniformly across every array
            // element but cannot omit only SOME elements by a per-element
            // predicate (see `visibility::host_rules`'s module docs,
            // "Deliberately not ported"). Whether THIS ROW is shown at all is
            // the kernel's job via `Resource::Clarification` below.
            let is_participant = is_admin
                || caller.is_some_and(|me| r.author_id == me || r.recipient_id == Some(me));

            let all_replies = replies_map.remove(&r.id).unwrap_or_default();
            let replies = all_replies
                .into_iter()
                .filter(|rep| is_admin || rep.is_public || is_participant)
                .map(|rep| ClarificationReplyResponse {
                    id: rep.id,
                    author_id: shown(rep.author_id).then_some(rep.author_id),
                    author_name: shown(rep.author_id).then(|| name_of(rep.author_id)),
                    author_display_name: shown(rep.author_id)
                        .then(|| display_name_of(rep.author_id))
                        .flatten(),
                    content: rep.content,
                    is_public: rep.is_public,
                    created_at: rep.created_at,
                })
                .collect();

            let resource = Resource::Clarification(r.id);
            let dto = ClarificationResponse {
                id: r.id,
                contest_id: r.contest_id,
                author_id,
                author_name,
                author_display_name,
                content: r.content,
                clarification_type: r.clarification_type,
                recipient_id,
                recipient_name,
                recipient_display_name,
                is_public: r.is_public,
                replies,
                resolved: r.resolved,
                resolved_at: r.resolved_at,
                resolved_by,
                resolved_by_name,
                problem_id: r.problem_id,
                claimed_by,
                claimed_by_name,
                claimed_at,
                pinned_at: r.pinned_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
            };
            (resource, dto)
        })
        .collect();

    // A denied row (kernel `Deny`, e.g. a private question this viewer is
    // neither the author, the recipient, nor `contest:manage` for) comes
    // back `None`, never as a placeholder, which would itself confirm the row
    // exists - see `visibility::host_rules::decide_clarification`.
    kernel
        .fetch_visible_batch(Action::Read, items)
        .await?
        .into_iter()
        .map(|visible| visible.map(|v| v.into_masked_json()).transpose())
        .collect()
}

/// The clarification a write just stored, as its author is shown it: only
/// its id when the kernel denies the caller a read of it, the same rule as
/// every other write that reflects its own result.
async fn render_written(
    state: &AppState,
    kernel: &VisibilityKernel<'_>,
    auth_user: &AuthUser,
    model: clarification::Model,
) -> Result<serde_json::Value, AppError> {
    let id = model.id;
    let rendered = render_threads(state, kernel, Replies::Of(auth_user), vec![model]).await?;
    Ok(rendered
        .into_iter()
        .next()
        .flatten()
        .unwrap_or_else(|| serde_json::json!({ "id": id })))
}

#[utoipa::path(
    get,
    path = "/",
    tag = "Clarifications",
    operation_id = "listClarifications",
    summary = "List clarifications for a contest",
    description = "Returns clarifications visible to the current user. Users with `contest:manage` see all, \
                   but a judge assigned to problems of the contest (`/judges`) sees the questions about those and the general ones; \
                   others see their own questions, public announcements, public replies, \
                   and direct messages addressed to them.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ClarificationListQuery,
    ),
    responses(
        (status = 200, description = "List of clarifications", body = ClarificationListResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, query, headers))]
pub async fn list_clarifications(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppQuery(query): AppQuery<ClarificationListQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    // The kernel OWNS the subject: one kernel per request per subject.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));
    let if_none_match = headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok());

    // Fail fast, before reading any clarification rows below, on a contest
    // the kernel knows is unreachable (missing, outside its activation
    // window, or private to a non-member - see
    // `visibility::host_rules::decide_contest`). This is a pure
    // reachability gate: the contest itself is never rendered from this
    // decision, so a `Redact` counts as `Allow` here. A missing contest is
    // the same 404 as an unreachable one.
    let contest = find_contest(&state.db, contest_id).await?;
    let scope = ResourceScope::ContestType(contest.contest_type.clone());
    let pending = own_start_pending(&state.db, &auth_user, &contest, state.clock.now()).await?;
    kernel.know_contest(contest);
    if kernel
        .decide(Action::Read, Resource::Contest(contest_id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    // A contestant who starts late reads none of the contest's
    // clarifications or announcements before their own start, and cannot
    // ask one, so they have none of their own yet.
    if pending {
        let etag = list_etag(auth_user.user_id, |_| {});
        return Ok(tagged_list(&etag, if_none_match, std::iter::empty()));
    }

    // Every participant polls this list. Where no plugin may narrow what a
    // clarification shows this viewer, rule 10 alone decides, and it shows
    // a public thread to every viewer party to none of it alike: those
    // threads are rendered once for every viewer of the contest (the staff,
    // shown every thread, aside) and only the viewer's own are rendered per
    // request.
    if query.r#type.is_none()
        && !auth_user.has_permission(perm::CONTEST_MANAGE)
        && !kernel.plugins_may_narrow(&scope, VisibilityKind::Clarification)
    {
        let public = public_threads(&state, &kernel, contest_id).await?;
        return own_and_public(
            &state,
            &kernel,
            &auth_user,
            contest_id,
            &public,
            if_none_match,
        )
        .await;
    }

    // Only the rows rule 10 can show this viewer are read; the kernel then
    // decides each. A participant reads the public rows and its own, not
    // every question in the contest.
    let subject = Subject::from_auth_user(&auth_user);
    let mut select = clarification::Entity::find()
        .filter(clarification::Column::ContestId.eq(contest_id))
        .filter(crate::visibility::clarifications_rule_10_shows(&subject));

    if let Some(ref type_filter) = query.r#type {
        select = select.filter(clarification::Column::ClarificationType.eq(type_filter.as_str()));
    }
    // A judge assigned to some of the contest's problems lists the questions
    // they answer.
    if let Some(listed) = JudgeScope::of(&state.db, &auth_user, contest_id)
        .await?
        .listed()
    {
        select = select.filter(listed);
    }

    // Which rows this viewer may see is the kernel's job
    // (`visibility::host_rules::decide_clarification`, rule 10, narrowed by
    // plugins): a row it denies comes back `None` from `render_threads` and
    // is dropped from `data`.
    let rows = newest_first(select).all(&state.db).await?;
    let threads: Vec<Vec<u8>> = render_threads(&state, &kernel, Replies::Of(&auth_user), rows)
        .await?
        .into_iter()
        .flatten()
        .map(|thread| serde_json::to_vec(&thread))
        .collect::<Result<_, _>>()
        .map_err(|e| AppError::Internal(format!("Failed to encode a clarification: {e}")))?;
    let etag = list_etag(auth_user.user_id, |hasher| {
        for thread in &threads {
            hash_part(hasher, thread);
        }
    });
    Ok(tagged_list(
        &etag,
        if_none_match,
        threads.iter().map(Vec::as_slice),
    ))
}

/// How long the public threads of a contest are served to every viewer
/// once rendered, at most: a write on this replica forgets them at once, and
/// one on another replica shows here this much later.
pub const PUBLIC_THREADS_MAX_AGE: Duration = Duration::from_secs(2);

/// The public threads of one contest as a viewer party to none of them is
/// shown them, newest first, each encoded once for every viewer it is
/// served to ([`AppStateInner::clarification_reads`](crate::state::AppStateInner::clarification_reads)).
#[derive(Clone)]
pub struct PublicThreads(Arc<[PublicThread]>);

struct PublicThread {
    id: i32,
    created_at: chrono::DateTime<chrono::Utc>,
    json: Box<[u8]>,
}

impl Kept for PublicThreads {
    fn bytes(&self) -> usize {
        self.0
            .iter()
            .map(|thread| std::mem::size_of::<PublicThread>() + thread.json.len())
            .sum()
    }
}

/// The owner every shared answer of contest `contest_id`'s clarifications is
/// kept under: a write to one of them forgets it.
fn public_threads_owner(contest_id: i32) -> String {
    contest_id.to_string()
}

/// Forget what the public threads of `contest_id` showed: a write changed a
/// clarification of it.
fn forget_public_threads(state: &AppState, contest_id: i32) {
    state
        .clarification_reads
        .forget(&public_threads_owner(contest_id));
}

/// The public threads of `contest_id`, rendered through `kernel` at most
/// once per [`PUBLIC_THREADS_MAX_AGE`] for every viewer of the contest. Only
/// called where rule 10 alone decides a clarification for the viewer, so
/// the kernel of whichever viewer renders them decides them as it would for
/// any other.
async fn public_threads(
    state: &AppState,
    kernel: &VisibilityKernel<'_>,
    contest_id: i32,
) -> Result<PublicThreads, AppError> {
    let key: [u8; 32] = Sha256::new()
        .chain_update(b"clarifications.public\0")
        .chain_update(contest_id.to_le_bytes())
        .finalize()
        .into();
    state
        .clarification_reads
        .get_or_compute_keyed(
            &[&public_threads_owner(contest_id)],
            key,
            PUBLIC_THREADS_MAX_AGE,
            // No plugin configuration shapes what rule 10 shows.
            0,
            // A change on another replica shows here within the age, a
            // live event's refetch included: never an older copy.
            shared_reads::Aged::Never,
            async || {
                let rows = newest_first(
                    clarification::Entity::find()
                        .filter(clarification::Column::ContestId.eq(contest_id))
                        .filter(clarification::Column::IsPublic.eq(true)),
                )
                .all(&state.db)
                .await?;
                let ids: Vec<_> = rows.iter().map(|r| (r.id, r.created_at)).collect();
                let rendered = render_threads(state, kernel, Replies::PublicOnly, rows).await?;
                let threads = ids
                    .into_iter()
                    .zip(rendered)
                    .filter_map(|((id, created_at), thread)| {
                        thread.map(|thread| {
                            serde_json::to_vec(&thread).map(|json| PublicThread {
                                id,
                                created_at,
                                json: json.into(),
                            })
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| {
                        AppError::Internal(format!("Failed to encode a clarification: {e}"))
                    })?;
                Ok(PublicThreads(threads.into()))
            },
        )
        .await
        .map_err(|unserved| match unserved {
            Unserved::Failed(e) => e,
            // The render reads the database alone: one that failed or ran
            // past the wait for every request behind it is a saturated one.
            Unserved::LeaderFailed { .. } | Unserved::Waited => AppError::DatabaseBusy,
        })
}

/// A render of the public threads reads the database alone: it fails only
/// busy when the database is busy or out.
impl shared_reads::Failure for AppError {
    fn busy(&self) -> bool {
        matches!(self, AppError::DatabaseBusy | AppError::DatabaseUnavailable)
    }
}

/// The list of a viewer neither staff nor narrowed by a plugin: `public`,
/// with each thread the viewer asked or was sent rendered for the viewer in
/// its place (with the private replies it may read), newest first.
async fn own_and_public(
    state: &AppState,
    kernel: &VisibilityKernel<'_>,
    auth_user: &AuthUser,
    contest_id: i32,
    public: &PublicThreads,
    if_none_match: Option<&str>,
) -> Result<Response, AppError> {
    let me = auth_user.user_id;
    let rows = newest_first(
        clarification::Entity::find()
            .filter(clarification::Column::ContestId.eq(contest_id))
            .filter(
                Condition::any()
                    .add(clarification::Column::AuthorId.eq(me))
                    .add(clarification::Column::RecipientId.eq(me)),
            ),
    )
    .all(&state.db)
    .await?;
    let keys: Vec<_> = rows.iter().map(|r| (r.created_at, r.id)).collect();
    let own: Vec<(Newest, Vec<u8>)> = keys
        .iter()
        .copied()
        .zip(render_threads(state, kernel, Replies::Of(auth_user), rows).await?)
        .filter_map(|(key, thread)| {
            thread.map(|thread| serde_json::to_vec(&thread).map(|json| (key, json)))
        })
        .collect::<Result<_, _>>()
        .map_err(|e| AppError::Internal(format!("Failed to encode a clarification: {e}")))?;

    // Every row read here is the viewer's, shown or not: none of them is
    // served from `public` in its place.
    let mine: HashSet<i32> = keys.iter().map(|(_, id)| *id).collect();
    let mut threads: Vec<(Newest, &[u8])> = public
        .0
        .iter()
        .filter(|thread| !mine.contains(&thread.id))
        .map(|thread| ((thread.created_at, thread.id), &*thread.json))
        .chain(own.iter().map(|(key, json)| (*key, json.as_slice())))
        .collect();
    threads.sort_by_key(|(newest, _)| std::cmp::Reverse(*newest));

    let etag = list_etag(me, |hasher| {
        for (_, thread) in &threads {
            hash_part(hasher, thread);
        }
    });
    Ok(tagged_list(
        &etag,
        if_none_match,
        threads.iter().map(|(_, json)| *json),
    ))
}

/// Where a thread sorts in a list, newest last: when it was asked, then its
/// id.
type Newest = (chrono::DateTime<chrono::Utc>, i32);

/// `select` newest first, by when each was asked, then by id.
fn newest_first(select: Select<clarification::Entity>) -> Select<clarification::Entity> {
    select
        .order_by_desc(clarification::Column::CreatedAt)
        .order_by_desc(clarification::Column::Id)
}

/// The entity tag of the list `parts` hashes, for `user_id` alone. It is
/// weak: the gzip and plain encodings of one list share it.
fn list_etag(user_id: i32, parts: impl FnOnce(&mut Sha256)) -> String {
    let mut hasher = Sha256::new();
    hasher.update(user_id.to_le_bytes());
    parts(&mut hasher);
    format!("W/\"{}\"", hex::encode(&hasher.finalize()[..16]))
}

fn hash_part(hasher: &mut Sha256, part: &[u8]) {
    hasher.update((part.len() as u64).to_le_bytes());
    hasher.update(part);
}

/// The list of `threads` (each encoded JSON) tagged `etag`, or a bodiless
/// 304 when the client already holds it (`if_none_match` names the tag).
/// Every client revalidates before it reuses the list (`no-cache`), and no
/// cache between the server and the client keeps it (`private`).
fn tagged_list<'a>(
    etag: &str,
    if_none_match: Option<&str>,
    threads: impl Iterator<Item = &'a [u8]>,
) -> Response {
    let headers = [
        (ETAG, etag.to_string()),
        (CACHE_CONTROL, "private, no-cache".to_string()),
    ];
    if shared_reads::matches(if_none_match, etag) {
        return (StatusCode::NOT_MODIFIED, headers).into_response();
    }
    let mut body = b"{\"data\":[".to_vec();
    for (i, thread) in threads.enumerate() {
        if i > 0 {
            body.push(b',');
        }
        body.extend_from_slice(thread);
    }
    body.extend_from_slice(b"]}");
    (
        headers,
        [(CONTENT_TYPE, "application/json".to_string())],
        body,
    )
        .into_response()
}

#[utoipa::path(
    post,
    path = "/",
    tag = "Clarifications",
    operation_id = "createClarification",
    summary = "Create a clarification",
    description = "Participants can ask questions, at most 10 questions and replies a minute each. Users with `contest:manage` permission can also create announcements and direct messages to specific participants.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = CreateClarificationRequest,
    responses(
        (status = 201, description = "Clarification created", body = ClarificationResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED), or the caller is not registered for this public contest (CONTEST_NOT_REGISTERED)", body = ErrorBody),
        (status = 404, description = "Contest not found, or the recipient is not an active participant of it (NOT_FOUND)", body = ErrorBody),
        (status = 429, description = "Too many clarifications and replies from this user in the last minute (RATE_LIMITED); carries Retry-After", body = ErrorBody),
        (status = 503, description = "A plugin this request needs could not answer in time (PLUGIN_UNAVAILABLE); carries Retry-After", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn create_clarification(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<CreateClarificationRequest>,
) -> Result<impl IntoResponse, AppError> {
    validate_create_clarification(&payload)?;

    // The kernel OWNS the subject: one kernel per request per subject.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));

    // Fail fast, before any of the business-rule checks below, on a contest
    // the kernel already knows is unreachable. There is no clarification row
    // yet to decide about at POST time, only "can this subject reach this
    // contest at all" - so this reuses `Resource::Contest`/rules 1-4
    // via `Action::Clarify` (`host_decide` does not branch on `Action` for
    // `Resource::Contest`, so this matches the `Action::Read` gate in
    // `list_clarifications`). As there, this is a pure reachability gate, so
    // a `Redact` counts as `Allow`.
    if kernel
        .decide(Action::Clarify, Resource::Contest(contest_id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }

    let is_admin = auth_user.has_permission(perm::CONTEST_MANAGE);

    if !is_admin && payload.clarification_type != "question" {
        return Err(AppError::PermissionDenied);
    }

    // A question comes from a participant: seeing a public contest does not
    // let a stranger write into its clarification channel. Staff are exempt
    // from the participation rule and the per-user quota alike.
    if !is_admin {
        let contest = find_contest(&state.db, contest_id).await?;
        require_contest_participant(&state.db, &auth_user, &contest).await?;
        // A contestant who starts late asks nothing before their own start,
        // as they read nothing of the contest before it.
        require_own_start(&state.db, &auth_user, &contest, state.clock.now()).await?;
        // Before the start nobody but staff names a problem: which ids the
        // contest holds is as hidden as the problems themselves, and a
        // found-or-not answer would reveal it.
        if payload.problem_id.is_some() {
            require_contest_started(&auth_user, &contest, state.clock.now())?;
        }
        rate_limit::admit_clarification(&state.mq, auth_user.user_id).await?;
    }

    // Only admins may direct a clarification to a specific recipient. Honoring a
    // caller-supplied recipient_id for a non-admin would let a contestant inject
    // a privately-visible clarification into any chosen user's view.
    let recipient_id = if is_admin { payload.recipient_id } else { None };

    // A recipient is an active (not deleted) participant of this contest,
    // checked in one statement.
    if let Some(recipient_id) = recipient_id {
        let participants = contest_user::Entity::find()
            .select_only()
            .column(contest_user::Column::UserId)
            .filter(contest_user::Column::ContestId.eq(contest_id))
            .into_query();
        user::Entity::find_active_by_id(recipient_id)
            .filter(user::Column::Id.in_subquery(participants))
            .one(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound("Recipient not found in this contest".into()))?;
    }

    // A clarification is about one of this contest's problems, or about the
    // contest in general.
    if let Some(problem_id) = payload.problem_id {
        require_contest_problem(&state.db, contest_id, problem_id).await?;
        // A judge assigned to problems writes about those, or the contest
        // in general.
        if is_admin
            && !JudgeScope::of(&state.db, &auth_user, contest_id)
                .await?
                .covers(Some(problem_id))
        {
            return Err(AppError::PermissionDenied);
        }
    }

    // Only admins may publish a clarification to ALL participants. A non-admin's
    // supplied is_public is ignored (forced false), the same way recipient_id and
    // the announcement type are gated above - otherwise a contestant could set
    // is_public:true on their own "question" and broadcast arbitrary content to
    // every participant, an unmoderated cross-contestant channel.
    let is_public = if payload.clarification_type == "announcement" {
        true
    } else {
        is_admin && payload.is_public.unwrap_or(false)
    };

    let now = state.clock.now();
    let new = clarification::ActiveModel {
        contest_id: Set(contest_id),
        author_id: Set(auth_user.user_id),
        content: Set(payload.content.trim().to_string()),
        clarification_type: Set(payload.clarification_type.clone()),
        recipient_id: Set(recipient_id),
        is_public: Set(is_public),
        problem_id: Set(payload.problem_id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };

    let model = new.insert(&state.db).await?;
    forget_public_threads(&state, contest_id);
    state.live.clarification_changed(
        contest_id,
        model.is_public,
        model.author_id,
        model.recipient_id,
    );

    let resp = render_written(&state, &kernel, &auth_user, model).await?;
    Ok((StatusCode::CREATED, Json(resp)))
}

#[utoipa::path(
    post,
    path = "/{clarification_id}/reply",
    tag = "Clarifications",
    operation_id = "replyClarification",
    summary = "Reply to a clarification",
    description = "Users with `contest:manage` permission, the question author, or the DM recipient can reply. \
                   Multiple replies are allowed; a participant's replies count toward the same 10 a minute as their questions. When an admin sets `is_public`, the reply and its question become visible to every participant; \
                   `is_public` from anyone else is ignored. `resolve` marks the thread answered with the reply, for staff and the question's author; \
                   without it, a reply from the question's author or the message's recipient opens a resolved thread again; \
                   a staff reply also releases the question's claim.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("clarification_id" = i32, Path, description = "Clarification ID"),
    ),
    request_body = ReplyClarificationRequest,
    responses(
        (status = 200, description = "Reply saved", body = ClarificationResponse),
        (status = 400, description = "Validation error (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Clarification not found (NOT_FOUND)", body = ErrorBody),
        (status = 429, description = "Too many clarifications and replies from this user in the last minute (RATE_LIMITED); carries Retry-After. Staff replies are not counted.", body = ErrorBody),
        (status = 503, description = "A plugin this request needs could not answer in time (PLUGIN_UNAVAILABLE); carries Retry-After", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn reply_clarification(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, clarification_id)): AppPath<(i32, i32)>,
    AppJson(payload): AppJson<ReplyClarificationRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    validate_reply_clarification(&payload)?;

    // The kernel OWNS the subject: one kernel per request per subject.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));

    // Fail fast, before the row lookup below, on a contest the kernel
    // already knows is unreachable - the same `Resource::Contest`/
    // `Action::Clarify` gate `create_clarification` uses. Without this, a
    // stranger to a private or inactive contest could distinguish an
    // existing clarification id (403 PermissionDenied, since the row exists
    // but they're neither admin, author, nor recipient) from a non-existing
    // one (404 NotFound) - confirming the row exists without ever being
    // authorized to see it. Gating reachability first collapses both cases
    // to the same 404, matching `list_clarifications`/`create_clarification`.
    if kernel
        .decide(Action::Clarify, Resource::Contest(contest_id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }

    let existing = find_active_child::<contest::Entity, clarification::Entity, _, _>(
        &state.db,
        clarification::Column::ContestId,
        contest_id,
        clarification_id,
        "Clarification",
    )
    .await?;

    // Staff on this thread: a judge assigned to other problems answers it
    // only as its author or recipient would.
    let is_admin = JudgeScope::of(&state.db, &auth_user, contest_id)
        .await?
        .covers_thread(&existing);
    let is_author = existing.author_id == auth_user.user_id;
    let is_recipient = existing.recipient_id == Some(auth_user.user_id);

    if !is_admin && !is_author && !is_recipient {
        return Err(AppError::PermissionDenied);
    }
    // A participant's replies share the per-user window with their questions;
    // staff are exempt, as they are when posting.
    if !is_admin {
        rate_limit::admit_clarification(&state.mq, auth_user.user_id).await?;
    }

    let now = state.clock.now();
    let txn = state.db.begin().await?;

    // Only admins may publish a reply to ALL participants - the same gate the
    // create path and set_reply_public enforce. A non-admin author/recipient
    // may reply, but their supplied `is_public` is forced false; otherwise they
    // could broadcast arbitrary content to every participant. A reply is only
    // ever shown under its question, so a public reply publishes the question.
    let reply_public = is_admin && payload.is_public;

    let new_reply = clarification_reply::ActiveModel {
        clarification_id: Set(clarification_id),
        author_id: Set(auth_user.user_id),
        content: Set(payload.content.trim().to_string()),
        is_public: Set(reply_public),
        created_at: Set(now),
        ..Default::default()
    };
    new_reply.insert(&txn).await?;

    // Staff and the asker may close the thread with the reply, as they may
    // with `resolve_clarification`. A judge's reply also releases their
    // claim: the question is answered.
    //
    // A contestant who writes without closing it has more to say, so the
    // thread opens again and waits on a judge: a follow-up sent while a
    // judge resolved the question is never left unseen under it.
    let asks = (is_author && existing.clarification_type == "question") || is_recipient;
    let resolve = payload.resolve && (is_admin || is_author);
    let mut active: clarification::ActiveModel = existing.into();
    active.updated_at = Set(now);
    if reply_public {
        active.is_public = Set(true);
    }
    if resolve {
        active.resolved = Set(true);
        active.resolved_at = Set(Some(now));
        active.resolved_by = Set(Some(auth_user.user_id));
    } else if asks {
        active.resolved = Set(false);
        active.resolved_at = Set(None);
        active.resolved_by = Set(None);
    }
    if is_admin {
        active.claimed_by = Set(None);
        active.claimed_at = Set(None);
    }
    let model = active.update(&txn).await?;

    txn.commit().await?;
    forget_public_threads(&state, contest_id);
    state.live.clarification_changed(
        contest_id,
        model.is_public,
        model.author_id,
        model.recipient_id,
    );

    Ok(Json(
        render_written(&state, &kernel, &auth_user, model).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/{clarification_id}/replies/{reply_id}/public",
    tag = "Clarifications",
    operation_id = "setReplyPublic",
    summary = "Publish a reply or make it private",
    description = "Requires `contest:manage` permission. Sets whether a reply is public: publishing a private reply also publishes its question. \
                   Setting the visibility a reply already has changes nothing. A question stays public once published.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("clarification_id" = i32, Path, description = "Clarification ID"),
        ("reply_id" = i32, Path, description = "Reply ID"),
    ),
    request_body = SetReplyPublicRequest,
    responses(
        (status = 200, description = "The reply, with the visibility asked for", body = ClarificationReplyResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Reply or Clarification not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn set_reply_public(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, clarification_id, reply_id)): AppPath<(i32, i32, i32)>,
    AppJson(payload): AppJson<SetReplyPublicRequest>,
) -> Result<Json<ClarificationReplyResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;

    let txn = state.db.begin().await?;

    let parent = find_active_child::<contest::Entity, clarification::Entity, _, _>(
        &txn,
        clarification::Column::ContestId,
        contest_id,
        clarification_id,
        "Clarification",
    )
    .await?;

    if !JudgeScope::of(&txn, &auth_user, contest_id)
        .await?
        .covers_thread(&parent)
    {
        return Err(AppError::PermissionDenied);
    }

    let reply = clarification_reply::Entity::find_by_id(reply_id)
        .filter(clarification_reply::Column::ClarificationId.eq(clarification_id))
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound("Reply not found".into()))?;

    let new_is_public = payload.is_public;
    let thread_public = parent.is_public || new_is_public;
    let (thread_author, thread_recipient) = (parent.author_id, parent.recipient_id);
    let mut active: clarification_reply::ActiveModel = reply.into();
    active.is_public = Set(new_is_public);
    let updated = active.update(&txn).await?;

    // A reply is only ever shown under its question, so publishing the reply
    // publishes the question (the same rule `reply_clarification` applies).
    if new_is_public && !parent.is_public {
        let mut parent_active: clarification::ActiveModel = parent.into();
        parent_active.is_public = Set(true);
        parent_active.update(&txn).await?;
    }

    txn.commit().await?;
    forget_public_threads(&state, contest_id);
    state
        .live
        .clarification_changed(contest_id, thread_public, thread_author, thread_recipient);

    let author = user::Entity::find_by_id(updated.author_id)
        .one(&state.db)
        .await?;
    let author_name = author
        .as_ref()
        .map_or_else(|| "[Deleted]".into(), |u| u.username.clone());

    Ok(Json(ClarificationReplyResponse {
        id: updated.id,
        author_id: Some(updated.author_id),
        author_name: Some(author_name),
        author_display_name: author.map(|u| u.display_name),
        content: updated.content,
        is_public: updated.is_public,
        created_at: updated.created_at,
    }))
}

#[utoipa::path(
    post,
    path = "/{clarification_id}/resolve",
    tag = "Clarifications",
    operation_id = "resolveClarification",
    summary = "Resolve or reopen a clarification thread",
    description = "Users with `contest:manage` permission or the question author can mark a thread as resolved or reopen it.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("clarification_id" = i32, Path, description = "Clarification ID"),
    ),
    request_body = ResolveClarificationRequest,
    responses(
        (status = 200, description = "Status updated", body = ClarificationResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Clarification not found (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "A plugin this request needs could not answer in time (PLUGIN_UNAVAILABLE); carries Retry-After", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn resolve_clarification(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, clarification_id)): AppPath<(i32, i32)>,
    AppJson(payload): AppJson<ResolveClarificationRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    // The kernel OWNS the subject: one kernel per request per subject.
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));

    // Fail fast, before the row lookup below, on a contest the kernel
    // already knows is unreachable - same rationale and gate as
    // `reply_clarification` above: without this, a stranger to a private
    // or inactive contest could distinguish an existing clarification id
    // (403 PermissionDenied) from a non-existing one (404 NotFound).
    if kernel
        .decide(Action::Clarify, Resource::Contest(contest_id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }

    let existing = find_active_child::<contest::Entity, clarification::Entity, _, _>(
        &state.db,
        clarification::Column::ContestId,
        contest_id,
        clarification_id,
        "Clarification",
    )
    .await?;

    let is_admin = JudgeScope::of(&state.db, &auth_user, contest_id)
        .await?
        .covers_thread(&existing);
    let is_author = existing.author_id == auth_user.user_id;

    if !is_admin && !is_author {
        return Err(AppError::PermissionDenied);
    }

    let now = state.clock.now();
    let mut active: clarification::ActiveModel = existing.into();
    active.resolved = Set(payload.resolved);
    active.resolved_at = Set(if payload.resolved { Some(now) } else { None });
    active.resolved_by = Set(if payload.resolved {
        Some(auth_user.user_id)
    } else {
        None
    });
    if payload.resolved {
        active.claimed_by = Set(None);
        active.claimed_at = Set(None);
    }
    active.updated_at = Set(now);
    let model = active.update(&state.db).await?;
    forget_public_threads(&state, contest_id);
    state.live.clarification_changed(
        contest_id,
        model.is_public,
        model.author_id,
        model.recipient_id,
    );

    Ok(Json(
        render_written(&state, &kernel, &auth_user, model).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/{clarification_id}/claim",
    tag = "Clarifications",
    operation_id = "claimClarification",
    summary = "Claim a question to answer it, or release it",
    description = "Requires `contest:manage` permission. A claim tells the other judges who is answering, so two do not answer the same question; \
                   with `take_over` it takes over a question another judge holds, and without it their claim of the last ten minutes stands and the answer names them. A release clears only the caller's own claim. Only an unresolved question can be claimed. A judge's reply, or resolving the thread, releases the claim.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("clarification_id" = i32, Path, description = "Clarification ID"),
    ),
    request_body = ClaimClarificationRequest,
    responses(
        (status = 200, description = "Claim updated", body = ClarificationResponse),
        (status = 400, description = "Only an unresolved question can be claimed (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Clarification not found (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "A plugin this request needs could not answer in time (PLUGIN_UNAVAILABLE); carries Retry-After", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn claim_clarification(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, clarification_id)): AppPath<(i32, i32)>,
    AppJson(payload): AppJson<ClaimClarificationRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));

    let existing = find_active_child::<contest::Entity, clarification::Entity, _, _>(
        &state.db,
        clarification::Column::ContestId,
        contest_id,
        clarification_id,
        "Clarification",
    )
    .await?;

    if !JudgeScope::of(&state.db, &auth_user, contest_id)
        .await?
        .covers_thread(&existing)
    {
        return Err(AppError::PermissionDenied);
    }

    if payload.claimed && (existing.clarification_type != "question" || existing.resolved) {
        return Err(AppError::Validation(
            "Only an unresolved question can be claimed".into(),
        ));
    }

    let now = state.clock.now();
    // A release clears only the caller's own claim: a judge who leaves a
    // question another judge has since taken over leaves that claim alone.
    // The condition is in the UPDATE, so a takeover that lands meanwhile is
    // never overwritten.
    //
    // A claim lands only on a question still unresolved when it writes: an
    // answer that resolves it meanwhile clears the claim, and a claim
    // written after it would show the resolved question as taken. And it
    // lands on another judge's live claim only when it asks to take over:
    // a judge whose page is a moment old starts typing without knowing the
    // question is taken, and reads in the answer who holds it.
    let model = if payload.claimed {
        let claimed = clarification::Entity::update_many()
            .col_expr(
                clarification::Column::ClaimedBy,
                Expr::value(Some(auth_user.user_id)),
            )
            .col_expr(clarification::Column::ClaimedAt, Expr::value(Some(now)))
            .col_expr(clarification::Column::UpdatedAt, Expr::value(now))
            .filter(clarification::Column::Id.eq(existing.id))
            .filter(clarification::Column::Resolved.eq(false))
            .filter(
                Condition::any()
                    .add(Expr::value(payload.take_over))
                    .add(clarification::Column::ClaimedBy.is_null())
                    .add(clarification::Column::ClaimedBy.eq(auth_user.user_id))
                    .add(
                        clarification::Column::ClaimedAt
                            .lte(now - chrono::Duration::seconds(CLAIM_LAPSE_SECS)),
                    ),
            )
            .exec(&state.db)
            .await?;
        let row = find_active_child::<contest::Entity, clarification::Entity, _, _>(
            &state.db,
            clarification::Column::ContestId,
            contest_id,
            clarification_id,
            "Clarification",
        )
        .await?;
        if claimed.rows_affected == 0 && row.resolved {
            return Err(AppError::Validation(
                "Only an unresolved question can be claimed".into(),
            ));
        }
        row
    } else {
        clarification::Entity::update_many()
            .col_expr(
                clarification::Column::ClaimedBy,
                Expr::value(Option::<i32>::None),
            )
            .col_expr(
                clarification::Column::ClaimedAt,
                Expr::value(Option::<sea_orm::prelude::DateTimeUtc>::None),
            )
            .col_expr(clarification::Column::UpdatedAt, Expr::value(now))
            .filter(clarification::Column::Id.eq(clarification_id))
            .filter(clarification::Column::ClaimedBy.eq(auth_user.user_id))
            .exec(&state.db)
            .await?;
        find_active_child::<contest::Entity, clarification::Entity, _, _>(
            &state.db,
            clarification::Column::ContestId,
            contest_id,
            clarification_id,
            "Clarification",
        )
        .await?
    };
    // A claim moves the thread's `updated_at`, which every viewer of a
    // public thread reads, and shows on every other judge's desk.
    forget_public_threads(&state, contest_id);
    state.live.clarification_changed(
        contest_id,
        model.is_public,
        model.author_id,
        model.recipient_id,
    );

    Ok(Json(
        render_written(&state, &kernel, &auth_user, model).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/{clarification_id}/pin",
    tag = "Clarifications",
    operation_id = "pinClarification",
    summary = "Pin an announcement on top of the Q&A, or unpin it",
    description = "Requires `contest:manage` permission. A pinned announcement lists before every other thread for contestants and staff alike, \
                   the most recently pinned first; use it for an FAQ or a rule that holds for the whole contest. Only an announcement can be pinned. \
                   Pinning one already pinned keeps when it was first pinned.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("clarification_id" = i32, Path, description = "Clarification ID"),
    ),
    request_body = PinClarificationRequest,
    responses(
        (status = 200, description = "Pin updated", body = ClarificationResponse),
        (status = 400, description = "Only an announcement can be pinned (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Clarification not found (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "A plugin this request needs could not answer in time (PLUGIN_UNAVAILABLE); carries Retry-After", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn pin_clarification(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, clarification_id)): AppPath<(i32, i32)>,
    AppJson(payload): AppJson<PinClarificationRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));

    let existing = find_active_child::<contest::Entity, clarification::Entity, _, _>(
        &state.db,
        clarification::Column::ContestId,
        contest_id,
        clarification_id,
        "Clarification",
    )
    .await?;

    if existing.clarification_type != "announcement" {
        return Err(AppError::Validation(
            "Only an announcement can be pinned".into(),
        ));
    }

    // Asking for the state it already has changes nothing, so a retry or a
    // second judge pinning it too keeps its place among the pinned.
    let model = if payload.pinned == existing.pinned_at.is_some() {
        existing
    } else {
        let now = state.clock.now();
        let mut active: clarification::ActiveModel = existing.into();
        active.pinned_at = Set(payload.pinned.then_some(now));
        active.updated_at = Set(now);
        let model = active.update(&state.db).await?;
        forget_public_threads(&state, contest_id);
        state.live.clarification_changed(
            contest_id,
            model.is_public,
            model.author_id,
            model.recipient_id,
        );
        model
    };

    Ok(Json(
        render_written(&state, &kernel, &auth_user, model).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/answer",
    tag = "Clarifications",
    operation_id = "answerClarifications",
    summary = "Send one answer to several questions",
    description = "Requires `contest:manage` permission. Replies to every question named, 1 to 100 of them, with the same text, in one transaction. \
                   With `publish`, the answer is published once, under the earliest of the questions, which becomes public with it; \
                   the other askers get it as a private reply, so participants do not see the same answer repeated. \
                   With `resolve`, every question is marked answered. Each question's claim is released.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = AnswerClarificationsRequest,
    responses(
        (status = 200, description = "The answered questions, earliest first", body = ClarificationListResponse),
        (status = 400, description = "Validation error, or a named clarification is not a question (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "A named clarification is not in this contest (NOT_FOUND)", body = ErrorBody),
        (status = 503, description = "A plugin this request needs could not answer in time (PLUGIN_UNAVAILABLE); carries Retry-After", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn answer_clarifications(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<AnswerClarificationsRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    validate_answer_clarifications(&payload)?;
    let kernel = VisibilityKernel::new(&state, Subject::from_auth_user(&auth_user));

    let ids: Vec<i32> = payload
        .clarification_ids
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();

    let txn = state.db.begin().await?;
    // Locked, so a concurrent answer to the same questions waits for this one
    // instead of interleaving its replies.
    let rows = clarification::Entity::find()
        .filter(clarification::Column::ContestId.eq(contest_id))
        .filter(clarification::Column::Id.is_in(ids.iter().copied()))
        .filter(contest::Entity::active_exists(contest_id))
        .order_by_asc(clarification::Column::CreatedAt)
        .order_by_asc(clarification::Column::Id)
        .lock_exclusive()
        .all(&txn)
        .await?;
    if rows.len() != ids.len() {
        return Err(AppError::NotFound("Clarification not found".into()));
    }
    if rows.iter().any(|r| r.clarification_type != "question") {
        return Err(AppError::Validation(
            "Only questions can be answered together".into(),
        ));
    }
    let scope = JudgeScope::of(&txn, &auth_user, contest_id).await?;
    if !rows.iter().all(|r| scope.covers_thread(r)) {
        return Err(AppError::PermissionDenied);
    }

    let now = state.clock.now();
    let content = payload.content.trim().to_string();
    // The earliest question carries the published answer; every other asker
    // reads it under their own question.
    let published = payload.publish.then(|| rows[0].id);
    clarification_reply::Entity::insert_many(rows.iter().map(|r| {
        clarification_reply::ActiveModel {
            clarification_id: Set(r.id),
            author_id: Set(auth_user.user_id),
            content: Set(content.clone()),
            is_public: Set(published == Some(r.id)),
            created_at: Set(now),
            ..Default::default()
        }
    }))
    .exec(&txn)
    .await?;

    let mut update = clarification::Entity::update_many()
        .col_expr(clarification::Column::UpdatedAt, Expr::value(now))
        .col_expr(
            clarification::Column::ClaimedBy,
            Expr::value(Option::<i32>::None),
        )
        .col_expr(
            clarification::Column::ClaimedAt,
            Expr::value(Option::<sea_orm::prelude::DateTimeUtc>::None),
        );
    if payload.resolve {
        update = update
            .col_expr(clarification::Column::Resolved, Expr::value(true))
            .col_expr(clarification::Column::ResolvedAt, Expr::value(Some(now)))
            .col_expr(
                clarification::Column::ResolvedBy,
                Expr::value(Some(auth_user.user_id)),
            );
    }
    update
        .filter(clarification::Column::Id.is_in(ids.iter().copied()))
        .exec(&txn)
        .await?;
    if let Some(published) = published {
        clarification::Entity::update_many()
            .col_expr(clarification::Column::IsPublic, Expr::value(true))
            .filter(clarification::Column::Id.eq(published))
            .exec(&txn)
            .await?;
    }
    let rows = clarification::Entity::find()
        .filter(clarification::Column::Id.is_in(ids.iter().copied()))
        .order_by_asc(clarification::Column::CreatedAt)
        .order_by_asc(clarification::Column::Id)
        .all(&txn)
        .await?;
    txn.commit().await?;
    forget_public_threads(&state, contest_id);
    // A published answer reaches every page of the contest, so one change
    // covers every asker; private replies reach each asker and the staff.
    let heard: Vec<_> = match rows.iter().find(|r| r.is_public) {
        Some(public) => vec![public],
        None => rows.iter().collect(),
    };
    for row in heard {
        state.live.clarification_changed(
            contest_id,
            row.is_public,
            row.author_id,
            row.recipient_id,
        );
    }

    let data: Vec<serde_json::Value> =
        render_threads(&state, &kernel, Replies::Of(&auth_user), rows)
            .await?
            .into_iter()
            .flatten()
            .collect();
    Ok(Json(serde_json::json!({ "data": data })))
}

fn template_response(t: clarification_template::Model) -> ClarificationTemplateResponse {
    ClarificationTemplateResponse {
        id: t.id,
        title: t.title,
        content: t.content,
        created_at: t.created_at,
    }
}

/// The most canned replies one contest keeps.
const TEMPLATES_MAX: u64 = 200;

#[utoipa::path(
    get,
    path = "/templates",
    tag = "Clarifications",
    operation_id = "listClarificationTemplates",
    summary = "List a contest's canned replies",
    description = "Requires `contest:manage` permission. The canned replies the contest's judges share, by title.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "Canned replies", body = ClarificationTemplateListResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn list_clarification_templates(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<ClarificationTemplateListResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, contest_id).await?;
    let data = clarification_template::Entity::find()
        .filter(clarification_template::Column::ContestId.eq(contest_id))
        .order_by_asc(clarification_template::Column::Title)
        .order_by_asc(clarification_template::Column::Id)
        .all(&state.db)
        .await?
        .into_iter()
        .map(template_response)
        .collect();
    Ok(Json(ClarificationTemplateListResponse { data }))
}

#[utoipa::path(
    post,
    path = "/templates",
    tag = "Clarifications",
    operation_id = "createClarificationTemplate",
    summary = "Save a canned reply",
    description = "Requires `contest:manage` permission. Saves a reply the contest's judges can pick by its title, at most 200 a contest.",
    params(("id" = i32, Path, description = "Contest ID")),
    request_body = CreateClarificationTemplateRequest,
    responses(
        (status = 201, description = "Canned reply saved", body = ClarificationTemplateResponse),
        (status = 400, description = "Validation error, or the contest already keeps 200 (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn create_clarification_template(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
    AppJson(payload): AppJson<CreateClarificationTemplateRequest>,
) -> Result<impl IntoResponse, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    validate_template(&payload)?;
    find_contest(&state.db, contest_id).await?;
    // The count and the insert share a transaction holding the contest row,
    // so two judges saving at once cannot both pass the cap.
    let txn = state.db.begin().await?;
    contest::Entity::find_by_id(contest_id)
        .lock_exclusive()
        .one(&txn)
        .await?;
    let kept = clarification_template::Entity::find()
        .filter(clarification_template::Column::ContestId.eq(contest_id))
        .count(&txn)
        .await?;
    if kept >= TEMPLATES_MAX {
        return Err(AppError::Validation(format!(
            "A contest keeps at most {TEMPLATES_MAX} canned replies"
        )));
    }
    let model = clarification_template::ActiveModel {
        contest_id: Set(contest_id),
        title: Set(payload.title.trim().to_string()),
        content: Set(payload.content.trim().to_string()),
        created_by: Set(auth_user.user_id),
        created_at: Set(state.clock.now()),
        ..Default::default()
    }
    .insert(&txn)
    .await?;
    txn.commit().await?;
    Ok((StatusCode::CREATED, Json(template_response(model))))
}

#[utoipa::path(
    delete,
    path = "/templates/{template_id}",
    tag = "Clarifications",
    operation_id = "deleteClarificationTemplate",
    summary = "Delete a canned reply",
    description = "Requires `contest:manage` permission.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("template_id" = i32, Path, description = "Canned reply ID"),
    ),
    responses(
        (status = 204, description = "Canned reply deleted"),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Canned reply not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn delete_clarification_template(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, template_id)): AppPath<(i32, i32)>,
) -> Result<StatusCode, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let deleted = clarification_template::Entity::delete_many()
        .filter(clarification_template::Column::Id.eq(template_id))
        .filter(clarification_template::Column::ContestId.eq(contest_id))
        .exec(&state.db)
        .await?;
    if deleted.rows_affected == 0 {
        return Err(AppError::NotFound("Canned reply not found".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The most judges one problem names.
const PROBLEM_JUDGES_MAX: usize = 50;

/// The accounts that hold `contest:manage`, by username, among `only` when
/// given: who may be assigned a contest problem's questions.
async fn judge_candidates<C: ConnectionTrait>(
    db: &C,
    only: Option<&[i32]>,
) -> Result<Vec<ClarificationJudge>, AppError> {
    #[derive(FromQueryResult)]
    struct Row {
        user_id: i32,
        username: String,
        display_name: String,
    }
    let mut values: Vec<Value> = vec![perm::CONTEST_MANAGE.into()];
    let only_sql = match only {
        Some(ids) => {
            values.push(ids.to_vec().into());
            " AND u.id = ANY($2)"
        }
        None => "",
    };
    let rows = Row::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "SELECT DISTINCT u.id AS user_id, u.username, u.display_name \
             FROM \"user\" u \
             JOIN user_role ur ON ur.user_id = u.id \
             JOIN role_permission rp ON rp.role = ur.role \
             WHERE rp.permission = $1 AND u.deleted_at IS NULL{only_sql} \
             ORDER BY u.username"
        ),
        values,
    ))
    .all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| ClarificationJudge {
            user_id: r.user_id,
            username: r.username,
            display_name: r.display_name,
        })
        .collect())
}

#[utoipa::path(
    get,
    path = "/judges",
    tag = "Clarifications",
    operation_id = "listClarificationJudges",
    summary = "Who answers the questions about which problem",
    description = "Requires `contest:manage` permission. The judges assigned to each problem of the contest, who can be assigned, \
                   and the problems the caller is assigned. A judge assigned to any problem of a contest answers only the questions \
                   about their problems and the questions about the contest in general; a judge assigned to none answers every question.",
    params(("id" = i32, Path, description = "Contest ID")),
    responses(
        (status = 200, description = "The contest's judge assignments", body = ClarificationJudgesResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn list_clarification_judges(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath(contest_id): AppPath<i32>,
) -> Result<Json<ClarificationJudgesResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    find_contest(&state.db, contest_id).await?;

    #[derive(FromQueryResult)]
    struct Row {
        problem_id: i32,
        user_id: i32,
        username: String,
        display_name: String,
    }
    let rows = Row::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT j.problem_id, u.id AS user_id, u.username, u.display_name \
         FROM contest_problem_judge j \
         JOIN contest_problem cp \
           ON cp.contest_id = j.contest_id AND cp.problem_id = j.problem_id \
         JOIN \"user\" u ON u.id = j.user_id \
         WHERE j.contest_id = $1 AND u.deleted_at IS NULL \
         ORDER BY cp.position, cp.problem_id, u.username",
        [contest_id.into()],
    ))
    .all(&state.db)
    .await?;
    let mut problems: Vec<ProblemJudges> = Vec::new();
    let mut mine = Vec::new();
    for r in rows {
        if r.user_id == auth_user.user_id {
            mine.push(r.problem_id);
        }
        let judge = ClarificationJudge {
            user_id: r.user_id,
            username: r.username,
            display_name: r.display_name,
        };
        match problems.last_mut() {
            Some(last) if last.problem_id == r.problem_id => last.judges.push(judge),
            _ => problems.push(ProblemJudges {
                problem_id: r.problem_id,
                judges: vec![judge],
            }),
        }
    }
    let candidates = judge_candidates(&state.db, None).await?;
    let can_assign = mine.is_empty() || auth_user.has_permission(perm::SYSTEM_ADMIN);
    Ok(Json(ClarificationJudgesResponse {
        problems,
        candidates,
        mine,
        can_assign,
    }))
}

#[utoipa::path(
    put,
    path = "/judges/{problem_id}",
    tag = "Clarifications",
    operation_id = "setProblemJudges",
    summary = "Set who answers the questions about a problem",
    description = "Requires `contest:manage` permission, and that the caller is assigned to no problem of the contest, \
                   so a judge cannot widen their own scope, or holds `system:admin`. Only a caller with `system:admin` may name themself. Replaces the problem's judges with those named, at most 50, \
                   each an account holding `contest:manage`; an empty list clears them. \
                   A judge assigned to any problem answers only the questions about their problems and the general ones.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("problem_id" = i32, Path, description = "Problem ID"),
    ),
    request_body = SetProblemJudgesRequest,
    responses(
        (status = 200, description = "The contest's judge assignments, as the change left them", body = ClarificationJudgesResponse),
        (status = 400, description = "Too many judges, or an account named does not hold `contest:manage` (VALIDATION_ERROR)", body = ErrorBody),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Contest not found, or the problem is not in it (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user, payload))]
pub async fn set_problem_judges(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, problem_id)): AppPath<(i32, i32)>,
    AppJson(payload): AppJson<SetProblemJudgesRequest>,
) -> Result<Json<ClarificationJudgesResponse>, AppError> {
    auth_user.require_permission(perm::CONTEST_MANAGE)?;
    let user_ids: Vec<i32> = payload
        .user_ids
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if user_ids.len() > PROBLEM_JUDGES_MAX {
        return Err(AppError::Validation(format!(
            "At most {PROBLEM_JUDGES_MAX} judges a problem"
        )));
    }
    find_contest(&state.db, contest_id).await?;
    require_contest_problem(&state.db, contest_id, problem_id).await?;

    let txn = state.db.begin().await?;
    let assigns_always = auth_user.has_permission(perm::SYSTEM_ADMIN);
    if !assigns_always
        && !JudgeScope::of(&txn, &auth_user, contest_id)
            .await?
            .assigns()
    {
        return Err(AppError::PermissionDenied);
    }
    // Their own assignment would take this page away from them, with no way
    // back but another judge.
    if !assigns_always && user_ids.contains(&auth_user.user_id) {
        return Err(AppError::Validation(
            "Another judge or an administrator has to assign you: an assigned judge cannot change who answers what".into(),
        ));
    }
    if !user_ids.is_empty() {
        let found = judge_candidates(&txn, Some(&user_ids)).await?;
        if found.len() != user_ids.len() {
            return Err(AppError::Validation(
                "Every judge assigned must hold contest:manage".into(),
            ));
        }
    }
    contest_problem_judge::Entity::delete_many()
        .filter(contest_problem_judge::Column::ContestId.eq(contest_id))
        .filter(contest_problem_judge::Column::ProblemId.eq(problem_id))
        .exec(&txn)
        .await?;
    if !user_ids.is_empty() {
        contest_problem_judge::Entity::insert_many(user_ids.iter().map(|&user_id| {
            contest_problem_judge::ActiveModel {
                contest_id: Set(contest_id),
                problem_id: Set(problem_id),
                user_id: Set(user_id),
            }
        }))
        .exec(&txn)
        .await?;
    }
    txn.commit().await?;
    state.live.clarification_judges_changed(contest_id);
    tracing::info!(
        contest_id,
        problem_id,
        by = auth_user.user_id,
        judges = user_ids.len(),
        "problem judges set"
    );

    list_clarification_judges(auth_user, State(state), AppPath(contest_id)).await
}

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
// `toggle_reply_public`/`resolve_clarification` are write paths on a single
// clarification the caller must already be the admin, author, or recipient
// of (asserted inline, since "is a party to this thread" has no
// `Resource::Clarification` read-decision equivalent) - the
// contest-reachability gate only prevents an unreachable contest's
// existing-vs-missing clarification id from being distinguishable via
// 403-vs-404; it does not replace the inline admin/author/recipient check.
// `user` here is read by `resolve_usernames`, a display helper, and by the
// recipient lookup, which accepts only an active participant. Pinned by the
// `tests/integration/visibility_matrix.rs::contest_clarification_list` suite
// and `tests/integration/clarification.rs::clarification_actions`.
use crate::entity::{clarification, clarification_reply, contest, contest_user, user};
use crate::error::{AppError, ErrorBody};
use crate::extractors::auth::AuthUser;
use crate::extractors::json::AppJson;
use crate::extractors::path::AppPath;
use crate::models::clarification::*;
use crate::services::shared_reads::{self, Kept, Unserved};
use crate::state::AppState;
use crate::utils::contest::{find_contest, require_contest_participant};
use crate::utils::rate_limit;
use crate::utils::soft_delete::{SoftDeletable, find_active_child};
use crate::visibility::{Action, Resource, ResourceScope, Subject, VisibilityKernel};

async fn resolve_usernames(
    db: &DatabaseConnection,
    user_ids: &HashSet<i32>,
) -> Result<HashMap<i32, String>, AppError> {
    if user_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let users: Vec<user::Model> = user::Entity::find()
        .filter(user::Column::Id.is_in(user_ids.iter().copied()))
        .all(db)
        .await?;

    Ok(users.into_iter().map(|u| (u.id, u.username)).collect())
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
    }

    let user_map = resolve_usernames(&state.db, &user_ids).await?;

    let items: Vec<(Resource, ClarificationResponse)> = rows
        .into_iter()
        .map(|r| {
            let author_name = user_map
                .get(&r.author_id)
                .cloned()
                .unwrap_or_else(|| "[Deleted]".into());
            let recipient_name = r.recipient_id.and_then(|rid| user_map.get(&rid).cloned());
            let resolved_by_name = r.resolved_by.and_then(|uid| user_map.get(&uid).cloned());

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
                    author_id: rep.author_id,
                    author_name: user_map
                        .get(&rep.author_id)
                        .cloned()
                        .unwrap_or_else(|| "[Deleted]".into()),
                    content: rep.content,
                    is_public: rep.is_public,
                    created_at: rep.created_at,
                })
                .collect();

            let resource = Resource::Clarification(r.id);
            let dto = ClarificationResponse {
                id: r.id,
                contest_id: r.contest_id,
                author_id: r.author_id,
                author_name,
                content: r.content,
                clarification_type: r.clarification_type,
                recipient_id: r.recipient_id,
                recipient_name,
                is_public: r.is_public,
                replies,
                resolved: r.resolved,
                resolved_at: r.resolved_at,
                resolved_by: r.resolved_by,
                resolved_by_name,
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
    description = "Returns clarifications visible to the current user. Users with `contest:manage` see all; \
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
    kernel.know_contest(contest);
    if kernel
        .decide(Action::Read, Resource::Contest(contest_id))
        .await?
        .is_denied()
    {
        return Err(AppError::NotFound("Contest not found".into()));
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
            &public_threads_owner(contest_id),
            key,
            PUBLIC_THREADS_MAX_AGE,
            // No plugin configuration shapes what rule 10 shows.
            0,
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
            Unserved::LeaderFailed | Unserved::Waited => AppError::DatabaseBusy,
        })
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

/// The entity tag of the list `parts` hashes, for `user_id` alone.
fn list_etag(user_id: i32, parts: impl FnOnce(&mut Sha256)) -> String {
    let mut hasher = Sha256::new();
    hasher.update(user_id.to_le_bytes());
    parts(&mut hasher);
    format!("\"{}\"", hex::encode(&hasher.finalize()[..16]))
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
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };

    let model = new.insert(&state.db).await?;
    forget_public_threads(&state, contest_id);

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
                   `is_public` from anyone else is ignored.",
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

    let is_admin = auth_user.has_permission(perm::CONTEST_MANAGE);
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
    // create path and toggle_reply_public enforce. A non-admin author/recipient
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

    let mut active: clarification::ActiveModel = existing.into();
    active.updated_at = Set(now);
    if reply_public {
        active.is_public = Set(true);
    }
    let model = active.update(&txn).await?;

    txn.commit().await?;
    forget_public_threads(&state, contest_id);

    Ok(Json(
        render_written(&state, &kernel, &auth_user, model).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/{clarification_id}/replies/{reply_id}/toggle-public",
    tag = "Clarifications",
    operation_id = "toggleReplyPublic",
    summary = "Toggle a reply's public visibility",
    description = "Requires `contest:manage` permission. Publishes a private reply, which also publishes its question, or makes a public reply private again. \
                   A question stays public once published.",
    params(
        ("id" = i32, Path, description = "Contest ID"),
        ("clarification_id" = i32, Path, description = "Clarification ID"),
        ("reply_id" = i32, Path, description = "Reply ID"),
    ),
    responses(
        (status = 200, description = "Reply visibility toggled", body = ClarificationReplyResponse),
        (status = 401, description = "Unauthorized (TOKEN_MISSING, TOKEN_INVALID)", body = ErrorBody),
        (status = 403, description = "Forbidden (PERMISSION_DENIED)", body = ErrorBody),
        (status = 404, description = "Reply or Clarification not found (NOT_FOUND)", body = ErrorBody),
    ),
    security(("jwt" = [])),
)]
#[instrument(skip(state, auth_user))]
pub async fn toggle_reply_public(
    auth_user: AuthUser,
    State(state): State<AppState>,
    AppPath((contest_id, clarification_id, reply_id)): AppPath<(i32, i32, i32)>,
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

    let reply = clarification_reply::Entity::find_by_id(reply_id)
        .filter(clarification_reply::Column::ClarificationId.eq(clarification_id))
        .one(&txn)
        .await?
        .ok_or_else(|| AppError::NotFound("Reply not found".into()))?;

    let new_is_public = !reply.is_public;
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

    let author_name = user::Entity::find_by_id(updated.author_id)
        .one(&state.db)
        .await?
        .map(|u| u.username)
        .unwrap_or_else(|| "[Deleted]".into());

    Ok(Json(ClarificationReplyResponse {
        id: updated.id,
        author_id: updated.author_id,
        author_name,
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

    let is_admin = auth_user.has_permission(perm::CONTEST_MANAGE);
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
    active.updated_at = Set(now);
    let model = active.update(&state.db).await?;
    forget_public_threads(&state, contest_id);

    Ok(Json(
        render_written(&state, &kernel, &auth_user, model).await?,
    ))
}

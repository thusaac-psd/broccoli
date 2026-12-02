//! The activity record contest staff settle appeals and review integrity
//! reports with: who signed in to an account, from which address and client,
//! when, and what the account sent.
//!
//! Writes are append-only rows of `account_event`, each made in the statement
//! or transaction of the request it records, so a sign-in, a refresh or a
//! sign-out costs no extra round trip for its record except where noted:
//!
//! - a sign-in is logged by the statement that opens its session
//!   (`auth_tokens::open_session`), which also drops the user's events older
//!   than [`RETENTION_DAYS`], so the record of an account is bounded without
//!   a sweeper;
//! - a refresh from an address other than the one the session last used logs
//!   [`EventKind::AddressChanged`] once, in the refresh's transaction
//!   ([`note_refresh`]);
//! - a failed sign-in on an existing account, a sign-out and a session ended
//!   by refresh-token reuse are one insert each ([`record`]);
//! - a submission carries its address and session in its own row.
//!
//! Reads ([`timeline`], [`review`]) are for staff holding
//! `contest:review_activity` and are scoped to one contest's participants.
//! Addresses are personal data: no plugin can read `account_event`, and the
//! submission columns holding them are not granted to plugins (migration
//! m0028).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::request::Parts;
use chrono::{DateTime, Duration, Utc};
use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, Statement};

use crate::client_ip::ClientIp;
use crate::error::AppError;

/// How long an account's events are kept. Appeals and integrity reviews come
/// within weeks of a contest; a year covers a season of contests.
pub const RETENTION_DAYS: i32 = 365;

/// Longest `User-Agent` kept, in characters; enough to tell the browser,
/// system and CLI version apart.
pub const USER_AGENT_MAX: usize = 256;

/// How far before a contest starts and after it ends a review looks: people
/// sign in before the start, and appeals ask about the minutes around it.
pub const WINDOW_MARGIN_MINUTES: i64 = 60;

/// Most accounts sharing one address that still reads as a small group (a
/// shared room, a household, two people at one machine) and is flagged. More
/// than this is a shared network such as a venue's NAT, shown but not
/// flagged, since a venue shows the server one address for everyone.
pub const SMALL_GROUP_MAX: usize = 4;

/// Most events or submissions a timeline returns of each kind.
const TIMELINE_LIMIT: i64 = 2000;

/// What an `account_event` row records. The wire name is what is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// A sign-in opened a session.
    SignedIn,
    /// A wrong password was given for this account.
    SignInFailed,
    /// The session was ended by a sign-out.
    SignedOut,
    /// The session was ended because a refresh token of it was presented
    /// again after it had been replaced: a copied token, or a lost response.
    SessionRevoked,
    /// The session refreshed from an address other than the one it last used.
    AddressChanged,
}

impl EventKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SignedIn => "signed_in",
            Self::SignInFailed => "sign_in_failed",
            Self::SignedOut => "signed_out",
            Self::SessionRevoked => "session_revoked",
            Self::AddressChanged => "address_changed",
        }
    }

    fn parse(stored: &str) -> Result<Self, AppError> {
        [
            Self::SignedIn,
            Self::SignInFailed,
            Self::SignedOut,
            Self::SessionRevoked,
            Self::AddressChanged,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == stored)
        .ok_or_else(|| AppError::Internal(format!("unknown account event kind {stored:?}")))
    }
}

/// How a sign-in was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInVia {
    /// A username and password, in the browser or the CLI.
    Password,
    /// A device code the user approved from a signed-in browser (the CLI).
    Device,
}

impl SignInVia {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Device => "device",
        }
    }

    fn parse(stored: &str) -> Result<Self, AppError> {
        [Self::Password, Self::Device]
            .into_iter()
            .find(|via| via.as_str() == stored)
            .ok_or_else(|| AppError::Internal(format!("unknown sign-in method {stored:?}")))
    }
}

/// Where a request came from, as the activity record keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestClient {
    /// The client address in canonical form (an IPv4-mapped IPv6 address
    /// reads as IPv4), when the server could tell it.
    pub addr: Option<String>,
    /// The `User-Agent`, cut to [`USER_AGENT_MAX`] characters.
    pub user_agent: Option<String>,
}

impl RequestClient {
    pub fn new(ip: Option<IpAddr>, headers: &HeaderMap) -> Self {
        Self {
            addr: ip.map(canonical_addr),
            user_agent: headers
                .get(axum::http::header::USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|ua| !ua.is_empty())
                .map(|ua| ua.chars().take(USER_AGENT_MAX).collect()),
        }
    }
}

/// The one form an address is stored and compared in.
pub fn canonical_addr(ip: IpAddr) -> String {
    ip.to_canonical().to_string()
}

impl<S> FromRequestParts<S> for RequestClient
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self::new(
            ClientIp::from_extensions(&parts.extensions),
            &parts.headers,
        ))
    }
}

const RECORD_SQL: &str = r#"
INSERT INTO account_event (user_id, kind, session_id, via, client_addr, user_agent, at)
VALUES ($1, $2, $3, NULL, $4, $5, now())
"#;

/// Log `kind` for `user_id` (and its session, if it has one).
pub async fn record<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    kind: EventKind,
    session_id: Option<i64>,
    client: &RequestClient,
) -> Result<(), AppError> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        RECORD_SQL,
        [
            user_id.into(),
            kind.as_str().into(),
            session_id.into(),
            client.addr.clone().into(),
            client.user_agent.clone().into(),
        ],
    ))
    .await?;
    Ok(())
}

/// Log a sign-out of each session in `ids` that still exists, before the
/// sessions are ended. One statement whatever the count.
pub async fn record_sign_outs<C: ConnectionTrait>(
    db: &C,
    ids: &[i64],
    client: &RequestClient,
) -> Result<(), AppError> {
    if ids.is_empty() {
        return Ok(());
    }
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"
INSERT INTO account_event (user_id, kind, session_id, via, client_addr, user_agent, at)
SELECT s.user_id, $2, s.id, NULL, $3, $4, now()
FROM auth_session s WHERE s.id = ANY($1)
"#,
        [
            ids.to_vec().into(),
            EventKind::SignedOut.as_str().into(),
            client.addr.clone().into(),
            client.user_agent.clone().into(),
        ],
    ))
    .await?;
    Ok(())
}

/// The session `$1` refreshed from `$2`: when that is not the address it last
/// used, remember it and log the change, in one statement.
const NOTE_REFRESH_SQL: &str = r#"
WITH moved AS (
    UPDATE auth_session SET client_addr = $2
    WHERE id = $1 AND $2::varchar IS NOT NULL AND client_addr IS DISTINCT FROM $2
    RETURNING id, user_id
)
INSERT INTO account_event (user_id, kind, session_id, via, client_addr, user_agent, at)
SELECT user_id, $3, id, NULL, $2, $4, now() FROM moved
"#;

/// Log the refresh of `session_id` from `client` if it moved address.
pub async fn note_refresh<C: ConnectionTrait>(
    db: &C,
    session_id: i64,
    client: &RequestClient,
) -> Result<(), AppError> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        NOTE_REFRESH_SQL,
        [
            session_id.into(),
            client.addr.clone().into(),
            EventKind::AddressChanged.as_str().into(),
            client.user_agent.clone().into(),
        ],
    ))
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Reads
// ---------------------------------------------------------------------------

/// The span a contest review looks at: the contest, widened by
/// [`WINDOW_MARGIN_MINUTES`] on each side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

impl Window {
    pub fn around(start: DateTime<Utc>, end: DateTime<Utc>) -> Self {
        let margin = Duration::minutes(WINDOW_MARGIN_MINUTES);
        Self {
            from: start - margin,
            to: end + margin,
        }
    }
}

/// One account event as a timeline shows it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct ActivityEvent {
    pub id: i64,
    pub kind: EventKind,
    pub session_id: Option<i64>,
    pub via: Option<SignInVia>,
    pub client_addr: Option<String>,
    pub user_agent: Option<String>,
    pub at: DateTime<Utc>,
}

/// One submission as a timeline shows it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
pub struct ActivitySubmission {
    pub id: i32,
    pub problem_id: i32,
    /// The problem's label in the contest, if it is still in it.
    pub problem_label: Option<String>,
    pub problem_title: String,
    pub language: String,
    pub status: String,
    pub verdict: Option<String>,
    pub score: Option<f64>,
    pub client_addr: Option<String>,
    pub session_id: Option<i64>,
    pub at: DateTime<Utc>,
}

/// One question the contestant asked, as a timeline shows it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct ActivityQuestion {
    pub id: i32,
    /// The question's first characters, enough to recognize it.
    pub excerpt: String,
    pub at: DateTime<Utc>,
}

/// What one contestant did around one contest, oldest first in each list.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
pub struct Timeline {
    pub events: Vec<ActivityEvent>,
    pub submissions: Vec<ActivitySubmission>,
    pub questions: Vec<ActivityQuestion>,
    /// A list reached its limit, so older entries are left out.
    pub truncated: bool,
}

#[derive(FromQueryResult)]
struct EventRow {
    id: i64,
    kind: String,
    session_id: Option<i64>,
    via: Option<String>,
    client_addr: Option<String>,
    user_agent: Option<String>,
    at: DateTime<Utc>,
}

#[derive(FromQueryResult)]
struct SubmissionRow {
    id: i32,
    problem_id: i32,
    problem_label: Option<String>,
    problem_title: String,
    language: String,
    status: String,
    verdict: Option<String>,
    score: Option<f64>,
    client_addr: Option<String>,
    session_id: Option<i64>,
    at: DateTime<Utc>,
}

#[derive(FromQueryResult)]
struct QuestionRow {
    id: i32,
    excerpt: String,
    at: DateTime<Utc>,
}

/// The newest [`TIMELINE_LIMIT`] of each list, returned oldest first.
const TIMELINE_EVENTS_SQL: &str = r#"
SELECT * FROM (
    SELECT id, kind, session_id, via, client_addr, user_agent, at
    FROM account_event
    WHERE user_id = $1 AND ($2::timestamptz IS NULL OR at >= $2) AND ($3::timestamptz IS NULL OR at <= $3)
    ORDER BY at DESC, id DESC LIMIT $4
) e ORDER BY at, id
"#;

const TIMELINE_SUBMISSIONS_SQL: &str = r#"
SELECT * FROM (
    SELECT s.id, s.problem_id, cp.label AS problem_label, p.title AS problem_title,
           s.language, s.status, s.verdict, s.score, s.client_addr, s.session_id,
           s.created_at AS at
    FROM submission s
    JOIN problem p ON p.id = s.problem_id
    LEFT JOIN contest_problem cp ON cp.contest_id = s.contest_id AND cp.problem_id = s.problem_id
    WHERE s.user_id = $1 AND s.contest_id = $2
    ORDER BY s.created_at DESC, s.id DESC LIMIT $3
) s ORDER BY at, id
"#;

const TIMELINE_QUESTIONS_SQL: &str = r#"
SELECT * FROM (
    SELECT id, left(content, 140) AS excerpt, created_at AS at
    FROM clarification
    WHERE author_id = $1 AND contest_id = $2
    ORDER BY created_at DESC, id DESC LIMIT $3
) q ORDER BY at, id
"#;

/// What `user_id` did in contest `contest_id`: its submissions and questions
/// in the contest, and its account events inside `window` (every event when
/// `window` is `None`).
pub async fn timeline<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    user_id: i32,
    window: Option<Window>,
) -> Result<Timeline, AppError> {
    let (from, to) = match window {
        Some(w) => (Some(w.from), Some(w.to)),
        None => (None, None),
    };
    let events = EventRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        TIMELINE_EVENTS_SQL,
        [
            user_id.into(),
            from.into(),
            to.into(),
            TIMELINE_LIMIT.into(),
        ],
    ))
    .all(db)
    .await?;
    let submissions = SubmissionRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        TIMELINE_SUBMISSIONS_SQL,
        [user_id.into(), contest_id.into(), TIMELINE_LIMIT.into()],
    ))
    .all(db)
    .await?;
    let questions = QuestionRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        TIMELINE_QUESTIONS_SQL,
        [user_id.into(), contest_id.into(), TIMELINE_LIMIT.into()],
    ))
    .all(db)
    .await?;

    let limit = TIMELINE_LIMIT as usize;
    let truncated = events.len() >= limit || submissions.len() >= limit || questions.len() >= limit;
    let events = events
        .into_iter()
        .map(|row| {
            Ok(ActivityEvent {
                id: row.id,
                kind: EventKind::parse(&row.kind)?,
                session_id: row.session_id,
                via: row.via.as_deref().map(SignInVia::parse).transpose()?,
                client_addr: row.client_addr,
                user_agent: row.user_agent,
                at: row.at,
            })
        })
        .collect::<Result<_, AppError>>()?;
    let submissions = submissions
        .into_iter()
        .map(|row| ActivitySubmission {
            id: row.id,
            problem_id: row.problem_id,
            problem_label: row.problem_label,
            problem_title: row.problem_title,
            language: row.language,
            status: row.status,
            verdict: row.verdict,
            score: row.score,
            client_addr: row.client_addr,
            session_id: row.session_id,
            at: row.at,
        })
        .collect();
    let questions = questions
        .into_iter()
        .map(|row| ActivityQuestion {
            id: row.id,
            excerpt: row.excerpt,
            at: row.at,
        })
        .collect();
    Ok(Timeline {
        events,
        submissions,
        questions,
        truncated,
    })
}

// ---------------------------------------------------------------------------
// People
// ---------------------------------------------------------------------------

/// An account as a review names it.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult, serde::Serialize, utoipa::ToSchema)]
pub struct ActivityUser {
    pub id: i32,
    pub username: String,
    pub display_name: String,
    /// The account was deleted; its record stays for review.
    pub is_deleted: bool,
    /// The account is a participant of the contest under review.
    pub is_participant: bool,
}

/// Most accounts a search returns.
pub const SEARCH_LIMIT: i64 = 20;

/// The accounts `ids` names, as seen from contest `contest_id`.
pub async fn people<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    ids: &[i32],
) -> Result<Vec<ActivityUser>, AppError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(
        ActivityUser::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r#"
SELECT u.id, u.username, u.display_name, u.deleted_at IS NOT NULL AS is_deleted,
       EXISTS (SELECT 1 FROM contest_user cu WHERE cu.contest_id = $1 AND cu.user_id = u.id)
           AS is_participant
FROM "user" u WHERE u.id = ANY($2) ORDER BY u.id
"#,
            [contest_id.into(), ids.to_vec().into()],
        ))
        .all(db)
        .await?,
    )
}

/// The participants of contest `contest_id` whose username or display name
/// contains `term` (an escaped `LIKE` fragment, see `models::shared::escape_like`),
/// those whose name starts with it first; at most [`SEARCH_LIMIT`].
pub async fn search_participants<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    escaped_term: &str,
) -> Result<Vec<ActivityUser>, AppError> {
    Ok(
        ActivityUser::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r#"
SELECT u.id, u.username, u.display_name, u.deleted_at IS NOT NULL AS is_deleted,
       true AS is_participant
FROM contest_user cu JOIN "user" u ON u.id = cu.user_id
WHERE cu.contest_id = $1
  AND (u.username ILIKE '%' || $2 || '%' OR u.display_name ILIKE '%' || $2 || '%')
ORDER BY (u.username ILIKE $2 || '%' OR u.display_name ILIKE $2 || '%') DESC,
         lower(u.username)
LIMIT $3
"#,
            [contest_id.into(), escaped_term.into(), SEARCH_LIMIT.into()],
        ))
        .all(db)
        .await?,
    )
}

/// How many participants contest `contest_id` has.
pub async fn participant_count<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
) -> Result<i64, AppError> {
    #[derive(FromQueryResult)]
    struct Count {
        count: i64,
    }
    let row = Count::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT count(*) AS count FROM contest_user WHERE contest_id = $1",
        [contest_id.into()],
    ))
    .one(db)
    .await?;
    Ok(row.map_or(0, |r| r.count))
}

impl Flag {
    /// The other accounts this flag names.
    pub fn people(&self) -> &[i32] {
        match self {
            Self::SharedAddress { others, .. } => others,
            _ => &[],
        }
    }
}

// ---------------------------------------------------------------------------
// Flags
// ---------------------------------------------------------------------------

/// Something in a contestant's activity a reviewer should look at, with the
/// evidence that raised it. Each is a lead, not a verdict: the timeline shows
/// what happened around it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Flag {
    /// Two sessions of the account were active at the same time from two
    /// different addresses: two devices in two places, or an account shared.
    /// Two sessions from one address (a browser and the CLI) are not flagged.
    ConcurrentAddresses {
        addresses: Vec<String>,
        /// When the overlap began and ended.
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    },
    /// The account used an address that at most [`SMALL_GROUP_MAX`] of the
    /// contest's participants used.
    SharedAddress {
        address: String,
        /// The other participants seen at the address.
        others: Vec<i32>,
    },
    /// Wrong passwords were given for the account during the review window.
    FailedSignIns { count: i64, last_at: DateTime<Utc> },
    /// A session of the account was ended because one of its refresh tokens
    /// was presented again after being replaced.
    SessionRevoked { at: DateTime<Utc> },
}

impl Flag {
    /// Lower sorts first: what most needs a reviewer's eyes.
    pub fn rank(&self) -> u8 {
        match self {
            Self::ConcurrentAddresses { .. } => 0,
            Self::SharedAddress { .. } => 1,
            Self::SessionRevoked { .. } => 2,
            Self::FailedSignIns { .. } => 3,
        }
    }
}

/// An address more than one participant used during the window.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct SharedAddress {
    pub address: String,
    /// The participants seen at it, by id, at most [`SHARED_USERS_LISTED`].
    pub user_ids: Vec<i32>,
    /// How many participants were seen at it in all.
    pub user_count: i64,
    /// More than [`SMALL_GROUP_MAX`] participants used it, as a venue's
    /// network does; not flagged on anyone.
    pub shared_network: bool,
}

/// Most participants a shared address lists by id.
pub const SHARED_USERS_LISTED: usize = 50;

/// What a contest's review shows: each participant with a flag, and the
/// addresses participants shared.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Review {
    pub flags: BTreeMap<i32, Vec<Flag>>,
    pub shared_addresses: Vec<SharedAddress>,
}

/// A stretch of one session's activity at one address: its first and last
/// moment seen there.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct Segment {
    pub user_id: i32,
    pub session_id: i64,
    pub client_addr: String,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
}

#[derive(FromQueryResult)]
struct AddressUsers {
    client_addr: String,
    user_ids: Vec<i32>,
}

#[derive(FromQueryResult)]
struct EventCount {
    user_id: i32,
    kind: String,
    count: i64,
    last_at: DateTime<Utc>,
}

/// Every moment a participant of contest `$1` was seen at an address during
/// `[$2, $3]`: a sign-in, an address change, or a submission to the contest.
/// Reached through `contest_user`, so each lookup uses the per-user indexes.
fn points_cte() -> String {
    format!(
        r#"
WITH participant AS (
    SELECT user_id FROM contest_user WHERE contest_id = $1
),
point AS (
    SELECT e.user_id, e.session_id, e.client_addr, e.at
    FROM participant p JOIN account_event e ON e.user_id = p.user_id
    WHERE e.at BETWEEN $2 AND $3 AND e.client_addr IS NOT NULL
      AND e.kind IN ('{signed_in}', '{address_changed}')
    UNION ALL
    SELECT s.user_id, s.session_id, s.client_addr, s.created_at
    FROM participant p JOIN submission s ON s.user_id = p.user_id
    WHERE s.contest_id = $1 AND s.client_addr IS NOT NULL
      AND s.created_at BETWEEN $2 AND $3
)
"#,
        signed_in = EventKind::SignedIn.as_str(),
        address_changed = EventKind::AddressChanged.as_str(),
    )
}

/// Build the review of contest `contest_id` over `window`. Three statements,
/// each bounded by the contest's participants and their activity in the
/// window; the flags are worked out from their aggregates in memory.
pub async fn review<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    window: Window,
) -> Result<Review, AppError> {
    let values =
        || -> [sea_orm::Value; 3] { [contest_id.into(), window.from.into(), window.to.into()] };
    let segments = Segment::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "{}
SELECT user_id, session_id, client_addr, min(at) AS first_at, max(at) AS last_at
FROM point WHERE session_id IS NOT NULL
GROUP BY user_id, session_id, client_addr",
            points_cte()
        ),
        values(),
    ))
    .all(db)
    .await?;
    let addresses = AddressUsers::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "{}
SELECT client_addr, array_agg(DISTINCT user_id ORDER BY user_id) AS user_ids
FROM point GROUP BY client_addr HAVING count(DISTINCT user_id) > 1",
            points_cte()
        ),
        values(),
    ))
    .all(db)
    .await?;
    let counts = EventCount::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            r#"
SELECT e.user_id, e.kind, count(*) AS count, max(e.at) AS last_at
FROM contest_user p JOIN account_event e ON e.user_id = p.user_id
WHERE p.contest_id = $1 AND e.at BETWEEN $2 AND $3
  AND e.kind IN ('{failed}', '{revoked}')
GROUP BY e.user_id, e.kind
"#,
            failed = EventKind::SignInFailed.as_str(),
            revoked = EventKind::SessionRevoked.as_str(),
        ),
        values(),
    ))
    .all(db)
    .await?;

    let mut review = Review::default();
    for (user_id, flag) in concurrent_addresses(&segments) {
        review.flags.entry(user_id).or_default().push(flag);
    }
    for group in addresses {
        let shared_network = group.user_ids.len() > SMALL_GROUP_MAX;
        if !shared_network {
            for &user_id in &group.user_ids {
                review
                    .flags
                    .entry(user_id)
                    .or_default()
                    .push(Flag::SharedAddress {
                        address: group.client_addr.clone(),
                        others: group
                            .user_ids
                            .iter()
                            .copied()
                            .filter(|&other| other != user_id)
                            .collect(),
                    });
            }
        }
        review.shared_addresses.push(SharedAddress {
            address: group.client_addr,
            user_count: group.user_ids.len() as i64,
            user_ids: group
                .user_ids
                .into_iter()
                .take(SHARED_USERS_LISTED)
                .collect(),
            shared_network,
        });
    }
    for row in counts {
        let flag = match EventKind::parse(&row.kind)? {
            EventKind::SignInFailed => Flag::FailedSignIns {
                count: row.count,
                last_at: row.last_at,
            },
            EventKind::SessionRevoked => Flag::SessionRevoked { at: row.last_at },
            other => {
                return Err(AppError::Internal(format!(
                    "the review counted unexpected events {}",
                    other.as_str()
                )));
            }
        };
        review.flags.entry(row.user_id).or_default().push(flag);
    }
    for flags in review.flags.values_mut() {
        flags.sort_by_key(Flag::rank);
    }
    // Small groups first, then the busiest addresses.
    review.shared_addresses.sort_by(|a, b| {
        a.shared_network
            .cmp(&b.shared_network)
            .then(b.user_count.cmp(&a.user_count))
            .then(a.address.cmp(&b.address))
    });
    Ok(review)
}

/// For each account, the first time two of its sessions were active at once
/// from different addresses, as one flag naming every address involved in
/// such overlaps. A session's activity at an address spans its first to last
/// moment seen there; two such spans of different sessions and addresses
/// that meet are an overlap. Sessions at the same address (a browser and the
/// CLI on one machine) never are.
pub fn concurrent_addresses(segments: &[Segment]) -> Vec<(i32, Flag)> {
    let mut by_user: HashMap<i32, Vec<&Segment>> = HashMap::new();
    for segment in segments {
        by_user.entry(segment.user_id).or_default().push(segment);
    }
    let mut flags = Vec::new();
    for (user_id, segments) in by_user {
        let mut addresses = BTreeSet::new();
        let mut first: Option<(DateTime<Utc>, DateTime<Utc>)> = None;
        for (i, a) in segments.iter().enumerate() {
            for b in &segments[i + 1..] {
                if a.session_id == b.session_id || a.client_addr == b.client_addr {
                    continue;
                }
                if a.first_at > b.last_at || b.first_at > a.last_at {
                    continue;
                }
                let overlap = (a.first_at.max(b.first_at), a.last_at.min(b.last_at));
                addresses.insert(a.client_addr.clone());
                addresses.insert(b.client_addr.clone());
                if first.is_none_or(|(from, _)| overlap.0 < from) {
                    first = Some(overlap);
                }
            }
        }
        if let Some((from, to)) = first {
            flags.push((
                user_id,
                Flag::ConcurrentAddresses {
                    addresses: addresses.into_iter().collect(),
                    from,
                    to,
                },
            ));
        }
    }
    flags.sort_by_key(|(user_id, _)| *user_id);
    flags
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap() + Duration::minutes(minute.into())
    }

    fn seg(user_id: i32, session_id: i64, addr: &str, first: u32, last: u32) -> Segment {
        Segment {
            user_id,
            session_id,
            client_addr: addr.into(),
            first_at: at(first),
            last_at: at(last),
        }
    }

    #[test]
    fn a_browser_and_the_cli_on_one_machine_are_not_flagged() {
        let segments = [
            seg(1, 10, "10.0.0.5", 0, 120),
            seg(1, 11, "10.0.0.5", 30, 90),
        ];
        assert!(concurrent_addresses(&segments).is_empty());
    }

    #[test]
    fn one_session_that_changes_address_is_not_flagged() {
        // A laptop that moved networks keeps its session.
        let segments = [
            seg(1, 10, "10.0.0.5", 0, 60),
            seg(1, 10, "10.0.0.9", 30, 120),
        ];
        assert!(concurrent_addresses(&segments).is_empty());
    }

    #[test]
    fn moving_to_another_machine_without_going_back_is_not_flagged() {
        let segments = [
            seg(1, 10, "10.0.0.5", 0, 60),
            seg(1, 11, "10.0.0.9", 61, 120),
        ];
        assert!(concurrent_addresses(&segments).is_empty());
    }

    #[test]
    fn two_sessions_active_at_once_from_two_addresses_are_flagged_with_the_overlap() {
        let segments = [
            seg(1, 10, "10.0.0.5", 0, 120),
            seg(1, 11, "198.51.100.7", 45, 50),
            seg(2, 20, "10.0.0.6", 0, 120),
        ];
        assert_eq!(
            concurrent_addresses(&segments),
            vec![(
                1,
                Flag::ConcurrentAddresses {
                    addresses: vec!["10.0.0.5".into(), "198.51.100.7".into()],
                    from: at(45),
                    to: at(50),
                }
            )]
        );
    }

    #[test]
    fn a_sign_in_elsewhere_in_the_middle_of_a_session_is_flagged() {
        // One moment seen elsewhere, inside the other session's span.
        let segments = [
            seg(1, 10, "10.0.0.5", 0, 120),
            seg(1, 11, "203.0.113.2", 60, 60),
        ];
        assert_eq!(concurrent_addresses(&segments).len(), 1);
    }

    #[test]
    fn the_earliest_overlap_is_reported_and_every_address_named() {
        let segments = [
            seg(1, 10, "a", 0, 200),
            seg(1, 11, "b", 100, 110),
            seg(1, 12, "c", 20, 30),
        ];
        let flags = concurrent_addresses(&segments);
        assert_eq!(
            flags,
            vec![(
                1,
                Flag::ConcurrentAddresses {
                    addresses: vec!["a".into(), "b".into(), "c".into()],
                    from: at(20),
                    to: at(30),
                }
            )]
        );
    }

    #[test]
    fn an_ipv4_mapped_address_is_stored_as_ipv4() {
        let mapped: IpAddr = "::ffff:192.0.2.1".parse().unwrap();
        assert_eq!(canonical_addr(mapped), "192.0.2.1");
    }

    #[test]
    fn the_user_agent_is_cut_to_its_limit() {
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::USER_AGENT,
            "x".repeat(USER_AGENT_MAX + 10).parse().unwrap(),
        );
        let client = RequestClient::new(None, &headers);
        assert_eq!(client.user_agent.unwrap().len(), USER_AGENT_MAX);
        assert_eq!(client.addr, None);
    }

    #[test]
    fn every_kind_round_trips_through_its_stored_name() {
        for kind in [
            EventKind::SignedIn,
            EventKind::SignInFailed,
            EventKind::SignedOut,
            EventKind::SessionRevoked,
            EventKind::AddressChanged,
        ] {
            assert_eq!(EventKind::parse(kind.as_str()).unwrap(), kind);
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::json!(kind.as_str())
            );
        }
        for via in [SignInVia::Password, SignInVia::Device] {
            assert_eq!(SignInVia::parse(via.as_str()).unwrap(), via);
        }
    }
}

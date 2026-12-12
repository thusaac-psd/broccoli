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
//! Reads ([`timeline_page`], [`review`]) are for staff holding
//! `contest:review_activity` and are scoped to one contest's participants.
//! Addresses are personal data: no plugin can read `account_event`, and the
//! submission columns holding them are not granted to plugins (migration
//! m0033).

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

    /// [`Window::around`] the contest from its start to its close as of
    /// `now`: its end moved by its pauses and its latest start.
    pub fn of_contest(contest: &crate::entity::contest::Model, now: DateTime<Utc>) -> Self {
        Self::around(
            contest.start_time,
            crate::utils::contest::closes_at(contest, now),
        )
    }
}

/// One thing a timeline shows: an account event, a submission or a question,
/// of the contestant `user_id`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TimelineEntry {
    Event {
        user_id: i32,
        id: i64,
        kind: EventKind,
        session_id: Option<i64>,
        via: Option<SignInVia>,
        client_addr: Option<String>,
        user_agent: Option<String>,
        at: DateTime<Utc>,
    },
    Submission {
        user_id: i32,
        id: i32,
        problem_id: i32,
        /// The problem's label in the contest, if it is still in it.
        problem_label: Option<String>,
        problem_title: String,
        language: String,
        status: String,
        verdict: Option<String>,
        score: Option<f64>,
        client_addr: Option<String>,
        session_id: Option<i64>,
        at: DateTime<Utc>,
    },
    Question {
        user_id: i32,
        id: i32,
        /// The question's first characters, enough to recognize it.
        excerpt: String,
        at: DateTime<Utc>,
    },
}

impl TimelineEntry {
    pub fn at(&self) -> DateTime<Utc> {
        match self {
            Self::Event { at, .. } | Self::Submission { at, .. } | Self::Question { at, .. } => *at,
        }
    }
}

/// Which entries a timeline page holds.
#[derive(Debug, Clone)]
pub struct TimelineFilter {
    /// One contestant, or two when comparing.
    pub users: Vec<i32>,
    /// The span of account events; every kept event when `None`.
    pub events: Option<Window>,
    pub access: bool,
    pub submissions: bool,
    pub questions: bool,
    /// Only what happened at this address (questions have none).
    pub address: Option<String>,
}

#[derive(FromQueryResult)]
struct EntryRow {
    entry_type: String,
    user_id: i32,
    id: i64,
    at: DateTime<Utc>,
    kind: Option<String>,
    session_id: Option<i64>,
    via: Option<String>,
    client_addr: Option<String>,
    user_agent: Option<String>,
    problem_id: Option<i32>,
    problem_label: Option<String>,
    problem_title: Option<String>,
    language: Option<String>,
    status: Option<String>,
    verdict: Option<String>,
    score: Option<f64>,
    excerpt: Option<String>,
}

/// Every entry of a timeline (`$1` contest, `$2` users, `$3`/`$4` the event
/// span, `$5`..`$7` which kinds, `$8` the address), in one order: by time,
/// then events before submissions before questions, then id.
const TIMELINE_CTE: &str = r#"
WITH entry AS (
    SELECT 'event' AS entry_type, e.user_id, e.id::bigint AS id, e.at,
           e.kind::text AS kind, e.session_id, e.via::text AS via, e.client_addr::text AS client_addr,
           e.user_agent::text AS user_agent, NULL::int AS problem_id, NULL::text AS problem_label,
           NULL::text AS problem_title, NULL::text AS language, NULL::text AS status,
           NULL::text AS verdict, NULL::float8 AS score, NULL::text AS excerpt, 0 AS rank
    FROM account_event e
    WHERE $5::bool AND e.user_id = ANY($2::int[])
      AND ($3::timestamptz IS NULL OR e.at >= $3) AND ($4::timestamptz IS NULL OR e.at <= $4)
      AND ($8::text IS NULL OR e.client_addr = $8)
    UNION ALL
    SELECT 'submission', s.user_id, s.id::bigint, s.created_at,
           NULL, s.session_id, NULL, s.client_addr::text, NULL, s.problem_id, cp.label::text,
           p.title::text, s.language::text, s.status::text, s.verdict::text, s.score::float8, NULL, 1
    FROM submission s
    JOIN problem p ON p.id = s.problem_id
    LEFT JOIN contest_problem cp ON cp.contest_id = s.contest_id AND cp.problem_id = s.problem_id
    WHERE $6::bool AND s.user_id = ANY($2::int[]) AND s.contest_id = $1
      AND ($8::text IS NULL OR s.client_addr = $8)
    UNION ALL
    SELECT 'question', c.author_id, c.id::bigint, c.created_at,
           NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL,
           left(c.content, 140), 2
    FROM clarification c
    WHERE $7::bool AND $8::text IS NULL AND c.author_id = ANY($2::int[]) AND c.contest_id = $1
)
"#;

/// One page of a timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct TimelinePage {
    pub entries: Vec<TimelineEntry>,
    /// How many entries the whole timeline holds.
    pub total: u64,
    /// The time of the entry just before this page, so a page knows whether
    /// a moment (the contest's start) falls between it and the one before.
    pub previous_at: Option<DateTime<Utc>>,
}

fn timeline_values(contest_id: i32, filter: &TimelineFilter) -> Vec<sea_orm::Value> {
    let (from, to) = match filter.events {
        Some(w) => (Some(w.from), Some(w.to)),
        None => (None, None),
    };
    vec![
        contest_id.into(),
        filter.users.clone().into(),
        from.into(),
        to.into(),
        filter.access.into(),
        filter.submissions.into(),
        filter.questions.into(),
        filter.address.clone().into(),
    ]
}

#[derive(FromQueryResult)]
struct Count {
    count: i64,
}

/// How many entries of the timeline come before `at`: the index of the first
/// entry at or after it.
pub async fn timeline_index_of<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    filter: &TimelineFilter,
    at: DateTime<Utc>,
) -> Result<u64, AppError> {
    let mut values = timeline_values(contest_id, filter);
    values.push(at.into());
    let row = Count::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!("{TIMELINE_CTE} SELECT count(*) AS count FROM entry WHERE at < $9"),
        values,
    ))
    .one(db)
    .await?;
    Ok(row.map_or(0, |r| r.count) as u64)
}

/// The `limit` entries of the timeline after the first `offset`, in order.
pub async fn timeline_page<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    filter: &TimelineFilter,
    offset: u64,
    limit: u64,
) -> Result<TimelinePage, AppError> {
    let total = Count::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!("{TIMELINE_CTE} SELECT count(*) AS count FROM entry"),
        timeline_values(contest_id, filter),
    ))
    .one(db)
    .await?
    .map_or(0, |r| r.count) as u64;

    // One row more before the page, when there is one, for `previous_at`.
    let before = u64::from(offset > 0);
    let mut values = timeline_values(contest_id, filter);
    values.push(((offset - before) as i64).into());
    values.push(((limit + before) as i64).into());
    let mut rows = EntryRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!("{TIMELINE_CTE} SELECT * FROM entry ORDER BY at, rank, id OFFSET $9 LIMIT $10"),
        values,
    ))
    .all(db)
    .await?
    .into_iter();
    let previous_at = if before == 1 {
        rows.next().map(|r| r.at)
    } else {
        None
    };
    let entries = rows.map(entry_of).collect::<Result<_, _>>()?;
    Ok(TimelinePage {
        entries,
        total,
        previous_at,
    })
}

fn missing(column: &str) -> AppError {
    AppError::Internal(format!("a timeline row has no {column}"))
}

fn entry_of(row: EntryRow) -> Result<TimelineEntry, AppError> {
    Ok(match row.entry_type.as_str() {
        "event" => TimelineEntry::Event {
            user_id: row.user_id,
            id: row.id,
            kind: EventKind::parse(row.kind.as_deref().ok_or_else(|| missing("kind"))?)?,
            session_id: row.session_id,
            via: row.via.as_deref().map(SignInVia::parse).transpose()?,
            client_addr: row.client_addr,
            user_agent: row.user_agent,
            at: row.at,
        },
        "submission" => TimelineEntry::Submission {
            user_id: row.user_id,
            id: i32::try_from(row.id).map_err(|_| missing("submission id"))?,
            problem_id: row.problem_id.ok_or_else(|| missing("problem_id"))?,
            problem_label: row.problem_label,
            problem_title: row.problem_title.ok_or_else(|| missing("problem_title"))?,
            language: row.language.ok_or_else(|| missing("language"))?,
            status: row.status.ok_or_else(|| missing("status"))?,
            verdict: row.verdict,
            score: row.score,
            client_addr: row.client_addr,
            session_id: row.session_id,
            at: row.at,
        },
        "question" => TimelineEntry::Question {
            user_id: row.user_id,
            id: i32::try_from(row.id).map_err(|_| missing("question id"))?,
            excerpt: row.excerpt.ok_or_else(|| missing("excerpt"))?,
            at: row.at,
        },
        other => {
            return Err(AppError::Internal(format!(
                "unknown timeline entry type {other}"
            )));
        }
    })
}

// ---------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------

/// How a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionEnd {
    SignedOut,
    SessionRevoked,
}

/// One sign-in session as the device a reviewer thinks in. Numbered from 1
/// in the order first seen; submissions sent with no session (before the
/// host recorded sessions) form one device with no `session_id`, numbered
/// last.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct ActivityDevice {
    pub number: u32,
    pub session_id: Option<i64>,
    /// How it signed in, when the sign-in is in the span looked at.
    pub via: Option<SignInVia>,
    pub user_agent: Option<String>,
    /// When it signed in, when that is in the span looked at.
    pub signed_in_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub ended_how: Option<SessionEnd>,
    /// Every address it was seen at, in the order first seen.
    pub addresses: Vec<String>,
    /// Its submissions to the contest.
    pub submissions: i64,
}

#[derive(FromQueryResult)]
struct SessionEvents {
    session_id: i64,
    first_at: DateTime<Utc>,
    signed_in_at: Option<DateTime<Utc>>,
    via: Option<String>,
    user_agent: Option<String>,
    ended_at: Option<DateTime<Utc>>,
    ended_kind: Option<String>,
    addresses: Vec<String>,
}

#[derive(FromQueryResult)]
struct SessionSubmissions {
    session_id: Option<i64>,
    first_at: DateTime<Utc>,
    count: i64,
    addresses: Vec<String>,
}

/// The devices of `user_id`: the sessions with account events in `window`
/// (every kept event when `None`) or submissions to contest `contest_id`.
pub async fn devices<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    user_id: i32,
    window: Option<Window>,
) -> Result<Vec<ActivityDevice>, AppError> {
    let (from, to) = match window {
        Some(w) => (Some(w.from), Some(w.to)),
        None => (None, None),
    };
    let events = SessionEvents::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            r#"
SELECT session_id,
       min(at) AS first_at,
       min(at) FILTER (WHERE kind = '{signed_in}') AS signed_in_at,
       (array_agg(via ORDER BY at) FILTER (WHERE kind = '{signed_in}'))[1]::text AS via,
       (array_agg(user_agent ORDER BY at) FILTER (WHERE user_agent IS NOT NULL))[1]::text AS user_agent,
       max(at) FILTER (WHERE kind IN ('{signed_out}', '{revoked}')) AS ended_at,
       (array_agg(kind ORDER BY at DESC) FILTER (WHERE kind IN ('{signed_out}', '{revoked}')))[1]::text AS ended_kind,
       coalesce(array_agg(client_addr::text ORDER BY at) FILTER (WHERE client_addr IS NOT NULL), '{{}}') AS addresses
FROM account_event
WHERE user_id = $1 AND session_id IS NOT NULL
  AND ($2::timestamptz IS NULL OR at >= $2) AND ($3::timestamptz IS NULL OR at <= $3)
GROUP BY session_id
"#,
            signed_in = EventKind::SignedIn.as_str(),
            signed_out = EventKind::SignedOut.as_str(),
            revoked = EventKind::SessionRevoked.as_str(),
        ),
        [user_id.into(), from.into(), to.into()],
    ))
    .all(db)
    .await?;
    let submissions = SessionSubmissions::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"
SELECT session_id, min(created_at) AS first_at, count(*) AS count,
       coalesce(array_agg(client_addr::text ORDER BY created_at) FILTER (WHERE client_addr IS NOT NULL), '{}') AS addresses
FROM submission WHERE user_id = $1 AND contest_id = $2
GROUP BY session_id
"#,
        [user_id.into(), contest_id.into()],
    ))
    .all(db)
    .await?;
    build_devices(events, submissions)
}

fn build_devices(
    events: Vec<SessionEvents>,
    submissions: Vec<SessionSubmissions>,
) -> Result<Vec<ActivityDevice>, AppError> {
    struct Draft {
        first_at: DateTime<Utc>,
        device: ActivityDevice,
        seen: Vec<(DateTime<Utc>, Vec<String>)>,
    }
    let mut drafts: BTreeMap<Option<i64>, Draft> = BTreeMap::new();
    for row in events {
        let ended_how = match row
            .ended_kind
            .as_deref()
            .map(EventKind::parse)
            .transpose()?
        {
            None => None,
            Some(EventKind::SignedOut) => Some(SessionEnd::SignedOut),
            Some(EventKind::SessionRevoked) => Some(SessionEnd::SessionRevoked),
            Some(other) => {
                return Err(AppError::Internal(format!(
                    "a session ended by {}",
                    other.as_str()
                )));
            }
        };
        drafts.insert(
            Some(row.session_id),
            Draft {
                first_at: row.first_at,
                device: ActivityDevice {
                    number: 0,
                    session_id: Some(row.session_id),
                    via: row.via.as_deref().map(SignInVia::parse).transpose()?,
                    user_agent: row.user_agent,
                    signed_in_at: row.signed_in_at,
                    ended_at: row.ended_at,
                    ended_how,
                    addresses: Vec::new(),
                    submissions: 0,
                },
                seen: vec![(row.first_at, row.addresses)],
            },
        );
    }
    for row in submissions {
        let draft = drafts.entry(row.session_id).or_insert_with(|| Draft {
            first_at: row.first_at,
            device: ActivityDevice {
                number: 0,
                session_id: row.session_id,
                via: None,
                user_agent: None,
                signed_in_at: None,
                ended_at: None,
                ended_how: None,
                addresses: Vec::new(),
                submissions: 0,
            },
            seen: Vec::new(),
        });
        draft.first_at = draft.first_at.min(row.first_at);
        draft.device.submissions = row.count;
        draft.seen.push((row.first_at, row.addresses));
    }
    let mut drafts: Vec<Draft> = drafts.into_values().collect();
    // The sessionless device goes last; the rest in the order first seen.
    drafts.sort_by_key(|d| {
        (
            d.device.session_id.is_none(),
            d.first_at,
            d.device.session_id,
        )
    });
    Ok(drafts
        .into_iter()
        .enumerate()
        .map(|(i, mut draft)| {
            draft.seen.sort_by_key(|(at, _)| *at);
            let mut addresses: Vec<String> = Vec::new();
            for address in draft.seen.into_iter().flat_map(|(_, list)| list) {
                if !addresses.contains(&address) {
                    addresses.push(address);
                }
            }
            draft.device.addresses = addresses;
            draft.device.number = i as u32 + 1;
            draft.device
        })
        .collect())
}

// ---------------------------------------------------------------------------
// Comparing two contestants
// ---------------------------------------------------------------------------

/// A problem two contestants both solved, with each one's first accepted
/// submission.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult, serde::Serialize, utoipa::ToSchema)]
pub struct SharedSolve {
    pub problem_id: i32,
    pub problem_label: Option<String>,
    pub problem_title: String,
    pub first_at: DateTime<Utc>,
    pub second_at: DateTime<Utc>,
}

/// What two contestants have in common in a contest.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct Overlap {
    /// Addresses both were seen at, sorted.
    pub addresses: Vec<String>,
    /// Problems both solved, the closest first accepted submissions first.
    pub solves: Vec<SharedSolve>,
}

#[derive(FromQueryResult)]
struct Address {
    client_addr: String,
}

/// The addresses both `first` and `second` were seen at (account events in
/// `window`, every kept one when `None`, and submissions to the contest), and
/// the problems of contest `contest_id` both solved.
pub async fn overlap<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    first: i32,
    second: i32,
    window: Option<Window>,
) -> Result<Overlap, AppError> {
    let (from, to) = match window {
        Some(w) => (Some(w.from), Some(w.to)),
        None => (None, None),
    };
    let users = vec![first, second];
    let addresses = Address::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"
WITH seen AS (
    SELECT user_id, client_addr::text AS client_addr FROM account_event
    WHERE user_id = ANY($1::int[]) AND client_addr IS NOT NULL
      AND ($3::timestamptz IS NULL OR at >= $3) AND ($4::timestamptz IS NULL OR at <= $4)
    UNION
    SELECT user_id, client_addr::text FROM submission
    WHERE user_id = ANY($1::int[]) AND contest_id = $2 AND client_addr IS NOT NULL
)
SELECT client_addr FROM seen GROUP BY client_addr
HAVING count(DISTINCT user_id) = 2 ORDER BY client_addr
"#,
        [users.into(), contest_id.into(), from.into(), to.into()],
    ))
    .all(db)
    .await?
    .into_iter()
    .map(|a| a.client_addr)
    .collect();
    let solves = SharedSolve::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"
WITH solved AS (
    SELECT user_id, problem_id, min(created_at) AS at FROM submission
    WHERE contest_id = $1 AND user_id IN ($2, $3) AND verdict = 'Accepted'
    GROUP BY user_id, problem_id
)
SELECT a.problem_id, cp.label::text AS problem_label, p.title::text AS problem_title,
       a.at AS first_at, b.at AS second_at
FROM solved a
JOIN solved b ON b.problem_id = a.problem_id AND b.user_id = $3
JOIN problem p ON p.id = a.problem_id
LEFT JOIN contest_problem cp ON cp.contest_id = $1 AND cp.problem_id = a.problem_id
WHERE a.user_id = $2
ORDER BY abs(extract(epoch FROM a.at - b.at)), a.problem_id
"#,
        [contest_id.into(), first.into(), second.into()],
    ))
    .all(db)
    .await?;
    Ok(Overlap { addresses, solves })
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

/// Most expired events one sweep statement deletes, so a sweep holds its
/// locks briefly however much has expired.
pub const SWEEP_BATCH: i64 = 10_000;

/// Delete every account event older than [`RETENTION_DAYS`], in batches of
/// [`SWEEP_BATCH`]; returns how many it deleted. Signing in also drops the
/// account's own expired events, but an account that never signs in again
/// is swept only here.
pub async fn sweep_expired<C: ConnectionTrait>(db: &C) -> Result<u64, AppError> {
    let mut deleted = 0;
    loop {
        let result = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r#"
DELETE FROM account_event WHERE id IN (
    SELECT id FROM account_event
    WHERE at < now() - make_interval(days => $1::int)
    LIMIT $2
)
"#,
                [RETENTION_DAYS.into(), SWEEP_BATCH.into()],
            ))
            .await?;
        deleted += result.rows_affected();
        if result.rows_affected() < SWEEP_BATCH as u64 {
            return Ok(deleted);
        }
    }
}

/// Whether every account `ids` names took part in contest `contest_id`:
/// registered for it, or submitted or asked a question in it (so an account
/// removed after it competed still counts). The review reads no one else.
pub async fn all_took_part<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    ids: &[i32],
) -> Result<bool, AppError> {
    #[derive(FromQueryResult)]
    struct Count {
        count: i64,
    }
    let mut distinct = ids.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    let row = Count::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"
SELECT count(*) AS count FROM unnest($2::int[]) AS t(id)
WHERE EXISTS (SELECT 1 FROM contest_user cu WHERE cu.contest_id = $1 AND cu.user_id = t.id)
   OR EXISTS (SELECT 1 FROM submission s WHERE s.user_id = t.id AND s.contest_id = $1)
   OR EXISTS (SELECT 1 FROM clarification c WHERE c.author_id = t.id AND c.contest_id = $1)
"#,
        [contest_id.into(), distinct.clone().into()],
    ))
    .one(db)
    .await?;
    Ok(row.is_some_and(|r| r.count == distinct.len() as i64))
}

/// One page of the participants of contest `contest_id` seen at `address`
/// during `window`, by username, and how many there are in all.
pub async fn address_people<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    window: Window,
    address: &str,
    offset: u64,
    limit: u64,
) -> Result<(Vec<ActivityUser>, u64), AppError> {
    #[derive(FromQueryResult)]
    struct Count {
        count: i64,
    }
    let values = || -> Vec<sea_orm::Value> {
        vec![
            contest_id.into(),
            window.from.into(),
            window.to.into(),
            address.into(),
        ]
    };
    let total = Count::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "{}
SELECT count(DISTINCT user_id) AS count FROM point WHERE client_addr = $4",
            points_cte()
        ),
        values(),
    ))
    .one(db)
    .await?
    .map_or(0, |r| r.count as u64);
    let mut page_values = values();
    page_values.push((limit as i64).into());
    page_values.push((offset as i64).into());
    let people = ActivityUser::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            r#"{},
seen AS (SELECT DISTINCT user_id FROM point WHERE client_addr = $4)
SELECT u.id, u.username, u.display_name, u.deleted_at IS NOT NULL AS is_deleted,
       EXISTS (SELECT 1 FROM contest_user cu WHERE cu.contest_id = $1 AND cu.user_id = u.id)
           AS is_participant
FROM seen JOIN "user" u ON u.id = seen.user_id
ORDER BY lower(u.username), u.id
LIMIT $5 OFFSET $6"#,
            points_cte()
        ),
        page_values,
    ))
    .all(db)
    .await?;
    Ok((people, total))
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
    /// different networks: two devices in two places, or an account shared.
    /// Two sessions seen on one network (a browser and the CLI, behind one
    /// address or one VPN) are not flagged; see [`concurrent_addresses`].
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

/// Most participants a shared address names; the rest are counted.
pub const SHARED_USERS_LISTED: usize = 5;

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
///
/// With a `subject`, only that participant's flags are worked out (the
/// segments and event counts read only theirs); the shared addresses are
/// still the contest's, since a shared address names everyone seen there.
pub async fn review<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    window: Window,
    subject: Option<i32>,
) -> Result<Review, AppError> {
    let values = || -> [sea_orm::Value; 4] {
        [
            contest_id.into(),
            window.from.into(),
            window.to.into(),
            subject.into(),
        ]
    };
    let segments = Segment::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "{}
SELECT user_id, session_id, client_addr, min(at) AS first_at, max(at) AS last_at
FROM point WHERE session_id IS NOT NULL AND ($4::int IS NULL OR user_id = $4)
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
        {
            let [contest, from, to, _] = values();
            [contest, from, to]
        },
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
  AND ($4::int IS NULL OR e.user_id = $4)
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
                if subject.is_some_and(|s| s != user_id) {
                    continue;
                }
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

/// The network an address belongs to, for telling places apart: its /24 for
/// IPv4 and its /64 for IPv6, the blocks a VPN or proxy pool, a carrier NAT
/// or a venue hands its exits out of. Anything that is not an address is its
/// own network.
pub fn network_of(addr: &str) -> String {
    match addr.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
        Ok(IpAddr::V4(v4)) => {
            let [a, b, c, _] = v4.octets();
            format!("{a}.{b}.{c}.0/24")
        }
        Ok(IpAddr::V6(v6)) => {
            let [a, b, c, d, ..] = v6.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}::/64")
        }
        Err(_) => addr.to_owned(),
    }
}

/// For each account, the first time two of its sessions were active at once
/// from different networks, as one flag naming every address involved in
/// such overlaps. A session's activity at an address spans its first to last
/// moment seen there; two such spans of different sessions on different
/// networks that meet are an overlap.
///
/// Contestants reach the server through VPNs and proxies whose exits change
/// from one connection to the next, so two sessions on one machine (a browser
/// and the CLI) can show different addresses at the same moment. Addresses
/// are therefore compared by [`network_of`], and two sessions that were ever
/// seen on a common network are taken to be in one place and never flagged.
pub fn concurrent_addresses(segments: &[Segment]) -> Vec<(i32, Flag)> {
    let mut by_user: HashMap<i32, Vec<&Segment>> = HashMap::new();
    let mut networks: HashMap<i64, BTreeSet<String>> = HashMap::new();
    for segment in segments {
        by_user.entry(segment.user_id).or_default().push(segment);
        networks
            .entry(segment.session_id)
            .or_default()
            .insert(network_of(&segment.client_addr));
    }
    let apart = |a: i64, b: i64| networks[&a].is_disjoint(&networks[&b]);
    let mut flags = Vec::new();
    for (user_id, segments) in by_user {
        let mut addresses = BTreeSet::new();
        let mut first: Option<(DateTime<Utc>, DateTime<Utc>)> = None;
        for (i, a) in segments.iter().enumerate() {
            for b in &segments[i + 1..] {
                if a.session_id == b.session_id || !apart(a.session_id, b.session_id) {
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
    fn a_browser_and_the_cli_behind_one_rotating_vpn_are_not_flagged() {
        // A VPN or proxy pool hands each connection an exit from one block.
        let segments = [
            seg(1, 10, "203.0.113.5", 0, 120),
            seg(1, 11, "203.0.113.77", 30, 90),
        ];
        assert!(concurrent_addresses(&segments).is_empty());
        let segments = [
            seg(1, 10, "2001:db8:1:2::5", 0, 120),
            seg(1, 11, "2001:db8:1:2:aaaa::9", 30, 90),
        ];
        assert!(concurrent_addresses(&segments).is_empty());
    }

    #[test]
    fn two_sessions_that_shared_a_network_are_not_flagged_where_their_exits_differ() {
        // The browser hopped between two VPN exits; the CLI on the same
        // machine was seen at one of them, then at the other.
        let segments = [
            seg(1, 10, "198.51.100.7", 0, 120),
            seg(1, 10, "203.0.113.5", 30, 60),
            seg(1, 11, "203.0.113.9", 40, 50),
            seg(1, 11, "192.0.2.1", 70, 80),
        ];
        assert!(concurrent_addresses(&segments).is_empty());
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
    fn devices_number_in_order_seen_with_the_sessionless_one_last() {
        let devices = build_devices(
            vec![SessionEvents {
                session_id: 7,
                first_at: at(10),
                signed_in_at: Some(at(10)),
                via: Some("password".into()),
                user_agent: Some("ua".into()),
                ended_at: Some(at(90)),
                ended_kind: Some("signed_out".into()),
                addresses: vec!["a".into(), "b".into(), "a".into()],
            }],
            vec![
                SessionSubmissions {
                    session_id: None,
                    first_at: at(0),
                    count: 2,
                    addresses: vec![],
                },
                SessionSubmissions {
                    // Signed in before the span looked at: known by its work.
                    session_id: Some(3),
                    first_at: at(5),
                    count: 1,
                    addresses: vec!["c".into()],
                },
                SessionSubmissions {
                    session_id: Some(7),
                    first_at: at(20),
                    count: 4,
                    addresses: vec!["b".into(), "d".into()],
                },
            ],
        )
        .unwrap();
        let summary: Vec<_> = devices
            .iter()
            .map(|d| (d.number, d.session_id, d.submissions, d.addresses.join(",")))
            .collect();
        assert_eq!(
            summary,
            vec![
                (1, Some(3), 1, "c".to_owned()),
                (2, Some(7), 4, "a,b,d".to_owned()),
                (3, None, 2, String::new()),
            ]
        );
        assert_eq!(devices[1].ended_how, Some(SessionEnd::SignedOut));
        assert_eq!(devices[1].via, Some(SignInVia::Password));
        assert_eq!(devices[0].signed_in_at, None);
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

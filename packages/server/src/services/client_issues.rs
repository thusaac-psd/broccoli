//! What signed-in users' browsers ran into, and the technical problems they
//! reported themselves, for the operations view: who is affected, and
//! whether it looks like the platform (many contestants at once) or one
//! machine.
//!
//! A browser reports an issue as it happens ([`record`]). Repeats of one
//! issue (one user, kind and fingerprint) within [`GROUP_MINUTES`] of the last
//! fold into one row that counts them, so a broken room cannot flood the
//! table; a user opens at most [`USER_QUOTA`] new rows per
//! [`GROUP_MINUTES`]. A report is never folded: each is its own row, for an
//! operator to resolve.

use chrono::{DateTime, Utc};
use common::db::DatabaseConnection;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, FromQueryResult, Statement, TransactionTrait};
use serde::{Deserialize, Serialize};

/// Minutes within which a repeat folds into its issue's row, and over which
/// a user's new rows are counted against [`USER_QUOTA`].
pub const GROUP_MINUTES: i64 = 10;
/// New rows a user's browser may open per [`GROUP_MINUTES`], reports aside.
pub const USER_QUOTA: i64 = 30;
/// Minutes the overview's per-kind counts cover.
pub const RECENT_MINUTES: i64 = 15;
/// Minutes that count as "just now" for users cut off from the server: the
/// newest end of [`RECENT_MINUTES`], which the rest is the background for.
pub const BURST_MINUTES: i64 = 3;
/// Days an issue is kept after it last happened.
pub const RETAIN_DAYS: i64 = 30;
/// Hours an unresolved report stays in the overview's open count.
pub const OPEN_REPORT_HOURS: i64 = 12;

/// What a browser ran into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClientIssueKind {
    /// A page crashed: an error the app did not handle.
    Crash,
    /// A request the server answered with a server error, or never answered.
    RequestFailed,
    /// The browser could not reach the server for a while; reported once it
    /// could again.
    ConnectionLost,
    /// The browser runs an older copy of the app than the server serves.
    Outdated,
    /// The user reported a technical problem themselves.
    Report,
}

impl ClientIssueKind {
    pub const ALL: [Self; 5] = [
        Self::Crash,
        Self::RequestFailed,
        Self::ConnectionLost,
        Self::Outdated,
        Self::Report,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Crash => "crash",
            Self::RequestFailed => "request_failed",
            Self::ConnectionLost => "connection_lost",
            Self::Outdated => "outdated",
            Self::Report => "report",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// One issue as [`record`] takes it.
#[derive(Debug, Clone)]
pub struct NewIssue<'a> {
    pub user_id: i32,
    pub contest_id: Option<i32>,
    pub kind: ClientIssueKind,
    /// What makes two reports the same issue (the failing endpoint, the
    /// error's message); ignored for a report.
    pub fingerprint: &'a str,
    pub summary: &'a str,
    pub detail: serde_json::Value,
    pub client_addr: Option<String>,
    /// The picture of the page the user attached to a report; ignored for
    /// any other kind.
    pub screenshot: Option<Screenshot>,
}

/// A picture of the page, as a report attaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    /// The image's type, read from its bytes (`image/jpeg`, `image/png`,
    /// `image/webp`).
    pub content_type: &'static str,
    pub data: Vec<u8>,
}

impl Screenshot {
    /// `data` as a screenshot, when it is a JPEG, PNG or WebP image; the
    /// type comes from the bytes, never from the client's word, so what is
    /// served back is only ever an image.
    pub fn sniff(data: Vec<u8>) -> Option<Self> {
        let content_type = if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "image/jpeg"
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
            "image/webp"
        } else {
            return None;
        };
        Some(Self { content_type, data })
    }
}

/// Records `issue`: folded into its open row when it repeats, otherwise a
/// new row within the user's quota (a report is always a new row, outside
/// the quota). A contest that does not exist is left out. A report's
/// screenshot is stored with its row, in the same statement. `false` when
/// the quota dropped it.
///
/// The user's issues are recorded one at a time, under a transaction-scoped
/// advisory lock on the user, so parallel requests neither pass the quota
/// together nor open one issue twice.
pub async fn record(db: &DatabaseConnection, issue: NewIssue<'_>) -> Result<bool, DbErr> {
    let kind = issue.kind.as_str();
    let txn = db.begin().await?;
    txn.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT pg_advisory_xact_lock(hashtext('client_issue'), $1)",
        [issue.user_id.into()],
    ))
    .await?;
    let row = txn
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "WITH hit AS (SELECT id FROM client_issue \
                              WHERE user_id = $1 AND kind = $3 AND fingerprint = $4 \
                                AND kind <> 'report' AND resolved_at IS NULL \
                                AND last_at > NOW() - interval '{GROUP_MINUTES} minutes' \
                              ORDER BY last_at DESC LIMIT 1 FOR UPDATE), \
                      bumped AS (UPDATE client_issue c SET occurrences = c.occurrences + 1, \
                                     last_at = NOW(), summary = $5, detail = $6, \
                                     contest_id = COALESCE((SELECT id FROM contest WHERE id = $2), c.contest_id), \
                                     client_addr = $7 \
                                 FROM hit WHERE c.id = hit.id RETURNING c.id), \
                      opened AS (INSERT INTO client_issue \
                                     (user_id, contest_id, kind, fingerprint, summary, detail, \
                                      client_addr) \
                                 SELECT $1, (SELECT id FROM contest WHERE id = $2), $3, $4, $5, $6, $7 \
                                 WHERE NOT EXISTS (SELECT 1 FROM bumped) \
                                   AND ($3 = 'report' \
                                        OR (SELECT COUNT(*) FROM client_issue \
                                            WHERE user_id = $1 AND kind <> 'report' \
                                              AND first_at > NOW() - interval '{GROUP_MINUTES} minutes') \
                                           < {USER_QUOTA}) \
                                 RETURNING id), \
                      shot AS (INSERT INTO client_issue_screenshot (issue_id, content_type, data) \
                               SELECT id, $8::varchar, $9::bytea FROM opened \
                               WHERE $3 = 'report' AND $9::bytea IS NOT NULL) \
                 SELECT (SELECT COUNT(*) FROM bumped) + (SELECT COUNT(*) FROM opened) AS kept"
            ),
            [
                issue.user_id.into(),
                issue.contest_id.into(),
                kind.into(),
                issue.fingerprint.into(),
                issue.summary.into(),
                issue.detail.into(),
                issue.client_addr.into(),
                issue.screenshot.as_ref().map(|s| s.content_type).into(),
                issue.screenshot.map(|s| s.data).into(),
            ],
        ))
        .await?;
    let kept: i64 = match row {
        Some(row) => row.try_get("", "kept")?,
        None => 0,
    };
    txn.commit().await?;
    Ok(kept > 0)
}

/// Deletes the issues that last happened over [`RETAIN_DAYS`] ago.
pub async fn prune<C: ConnectionTrait>(db: &C) -> Result<u64, DbErr> {
    let res = db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "DELETE FROM client_issue WHERE last_at < NOW() - interval '{RETAIN_DAYS} days'"
            ),
        ))
        .await?;
    Ok(res.rows_affected())
}

/// Users affected by one kind of issue in the last [`RECENT_MINUTES`].
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct KindCount {
    pub kind: String,
    pub users: i64,
    pub occurrences: i64,
}

/// The overview's figures: per kind, the users affected recently, and the
/// reports still open.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Recent {
    pub kinds: Vec<KindCount>,
    /// Users whose browser could not reach the server, or got server
    /// errors, recently: each counted once.
    pub unreachable_users: i64,
    /// Of those, the users cut off in the last [`BURST_MINUTES`].
    pub unreachable_now: i64,
    /// Users cut off earlier in the last [`RECENT_MINUTES`], before the
    /// last [`BURST_MINUTES`]: the background the newest are judged against.
    pub unreachable_before: i64,
    /// Users who ran into any issue recently (reports aside), each once.
    pub users: i64,
    pub open_reports: i64,
    /// When the latest open report arrived.
    pub newest_report_at: Option<DateTime<Utc>>,
}

pub async fn recent<C: ConnectionTrait>(db: &C) -> Result<Recent, DbErr> {
    let kinds = db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT kind, COUNT(DISTINCT user_id)::bigint AS users, \
                        SUM(occurrences)::bigint AS occurrences \
                 FROM client_issue \
                 WHERE last_at >= NOW() - interval '{RECENT_MINUTES} minutes' AND kind <> 'report' \
                 GROUP BY kind ORDER BY 2 DESC, kind"
            ),
        ))
        .await?
        .iter()
        .map(|row| KindCount::from_query_result(row, ""))
        .collect::<Result<Vec<_>, _>>()?;
    let counts = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT (SELECT COUNT(*) FROM client_issue \
                         WHERE kind = 'report' AND resolved_at IS NULL \
                           AND first_at >= NOW() - interval '{OPEN_REPORT_HOURS} hours')::bigint \
                            AS open_reports, \
                        (SELECT MAX(last_at) FROM client_issue \
                         WHERE kind = 'report' AND resolved_at IS NULL \
                           AND first_at >= NOW() - interval '{OPEN_REPORT_HOURS} hours') \
                            AS newest_report_at, \
                        (SELECT COUNT(DISTINCT user_id) FROM client_issue \
                         WHERE kind IN ('connection_lost', 'request_failed') \
                           AND last_at >= NOW() - interval '{RECENT_MINUTES} minutes')::bigint \
                            AS unreachable_users, \
                        (SELECT COUNT(DISTINCT user_id) FROM client_issue \
                         WHERE kind IN ('connection_lost', 'request_failed') \
                           AND last_at >= NOW() - interval '{BURST_MINUTES} minutes')::bigint \
                            AS unreachable_now, \
                        (SELECT COUNT(DISTINCT user_id) FROM client_issue \
                         WHERE kind IN ('connection_lost', 'request_failed') \
                           AND last_at >= NOW() - interval '{RECENT_MINUTES} minutes' \
                           AND last_at < NOW() - interval '{BURST_MINUTES} minutes')::bigint \
                            AS unreachable_before, \
                        (SELECT COUNT(DISTINCT user_id) FROM client_issue \
                         WHERE kind <> 'report' \
                           AND last_at >= NOW() - interval '{RECENT_MINUTES} minutes')::bigint \
                            AS users"
            ),
        ))
        .await?
        .ok_or_else(|| DbErr::RecordNotFound("the client issue counts".into()))?;
    Ok(Recent {
        kinds,
        unreachable_users: counts.try_get("", "unreachable_users")?,
        unreachable_now: counts.try_get("", "unreachable_now")?,
        unreachable_before: counts.try_get("", "unreachable_before")?,
        users: counts.try_get("", "users")?,
        open_reports: counts.try_get("", "open_reports")?,
        newest_report_at: counts.try_get("", "newest_report_at")?,
    })
}

/// An open report that arrived after a time ([`reports_after`]).
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct NewReport {
    pub id: i64,
    pub summary: String,
    pub contest_id: Option<i32>,
    pub last_at: DateTime<Utc>,
    pub username: String,
    pub display_name: String,
}

/// The open reports (those the overview counts) that arrived after `after`
/// (every one when `None`), latest first.
pub async fn reports_after<C: ConnectionTrait>(
    db: &C,
    after: Option<DateTime<Utc>>,
) -> Result<Vec<NewReport>, DbErr> {
    db.query_all_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!(
            "SELECT c.id, c.summary, c.contest_id, c.last_at, u.username, u.display_name \
             FROM client_issue c JOIN \"user\" u ON u.id = c.user_id \
             WHERE c.kind = 'report' AND c.resolved_at IS NULL \
               AND c.first_at >= NOW() - interval '{OPEN_REPORT_HOURS} hours' \
               AND ($1::timestamptz IS NULL OR c.last_at > $1) \
             ORDER BY c.last_at DESC, c.id DESC"
        ),
        [after.into()],
    ))
    .await?
    .iter()
    .map(|row| NewReport::from_query_result(row, ""))
    .collect()
}

/// One issue as the operations view lists it.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct Listed {
    pub id: i64,
    pub kind: String,
    pub summary: String,
    pub detail: serde_json::Value,
    pub occurrences: i32,
    pub client_addr: Option<String>,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub resolved_by: Option<String>,
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub contest_id: Option<i32>,
    pub contest_title: Option<String>,
    /// Whether the user attached a screenshot ([`screenshot`]).
    pub has_screenshot: bool,
    /// The user's latest submission (in the issue's contest when it has
    /// one), so an operator sees whether they can still submit.
    pub last_submission_id: Option<i32>,
    pub last_submission_status: Option<String>,
    pub last_submission_at: Option<DateTime<Utc>>,
}

/// What [`list`] selects.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// Matched against username and display name.
    pub search: Option<String>,
    pub kind: Option<ClientIssueKind>,
    pub user_id: Option<i32>,
    pub open_only: bool,
    /// Issues seen in the last this many minutes.
    pub since_minutes: i64,
}

/// The `WHERE` of `filter`, over `client_issue c` joined to its `"user" u`,
/// with its bind values; the kind left out when `with_kind` is false.
fn conditions(filter: &Filter, with_kind: bool) -> (Vec<sea_orm::Value>, String) {
    let mut values: Vec<sea_orm::Value> = vec![filter.since_minutes.into()];
    let mut clauses = vec!["c.last_at >= NOW() - make_interval(mins => $1::int)".to_string()];
    if let Some(search) = filter
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        values.push(format!("%{}%", crate::models::shared::escape_like(search)).into());
        let n = values.len();
        clauses.push(format!(
            "(u.username ILIKE ${n} ESCAPE '\\' OR u.display_name ILIKE ${n} ESCAPE '\\')"
        ));
    }
    if let (true, Some(kind)) = (with_kind, filter.kind) {
        values.push(kind.as_str().into());
        clauses.push(format!("c.kind = ${}", values.len()));
    }
    if let Some(user_id) = filter.user_id {
        values.push(user_id.into());
        clauses.push(format!("c.user_id = ${}", values.len()));
    }
    if filter.open_only {
        clauses.push("c.resolved_at IS NULL".into());
    }
    (values, clauses.join(" AND "))
}

/// One kind's share of what a filter selects: the users it reached and the
/// issues (rows, not repeats) listed under it.
#[derive(Debug, Clone, PartialEq, FromQueryResult)]
pub struct KindTally {
    pub kind: String,
    pub users: i64,
    pub issues: i64,
}

/// Users and issues per kind among what `filter` selects, whatever kind it
/// picks, the most users first: the figures a kind filter shows.
pub async fn kind_counts<C: ConnectionTrait>(
    db: &C,
    filter: &Filter,
) -> Result<Vec<KindTally>, DbErr> {
    let (values, where_) = conditions(filter, false);
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT c.kind, COUNT(DISTINCT c.user_id) AS users, COUNT(*) AS issues \
                 FROM client_issue c JOIN \"user\" u ON u.id = c.user_id \
                 WHERE {where_} GROUP BY c.kind ORDER BY users DESC, c.kind"
            ),
            values,
        ))
        .await?;
    rows.iter()
        .map(|row| KindTally::from_query_result(row, ""))
        .collect()
}

/// The page of issues `filter` selects, the latest first: `limit` of them
/// after skipping `offset`.
pub async fn list<C: ConnectionTrait>(
    db: &C,
    filter: &Filter,
    limit: u64,
    offset: u64,
) -> Result<Vec<Listed>, DbErr> {
    let (mut values, where_) = conditions(filter, true);
    values.push((limit as i64).into());
    let limit = values.len();
    values.push((offset as i64).into());
    let offset = values.len();
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT c.id, c.kind, c.summary, c.detail, c.occurrences, c.client_addr, \
                        c.first_at, c.last_at, c.resolved_at, r.display_name AS resolved_by, \
                        c.user_id, u.username, u.display_name, c.contest_id, \
                        ct.title AS contest_title, \
                        EXISTS (SELECT 1 FROM client_issue_screenshot cs \
                                WHERE cs.issue_id = c.id) AS has_screenshot, \
                        ls.id AS last_submission_id, ls.status AS last_submission_status, \
                        ls.created_at AS last_submission_at \
                 FROM client_issue c \
                 JOIN \"user\" u ON u.id = c.user_id \
                 LEFT JOIN \"user\" r ON r.id = c.resolved_by \
                 LEFT JOIN contest ct ON ct.id = c.contest_id \
                 LEFT JOIN LATERAL (SELECT s.id, s.status::text AS status, s.created_at \
                                    FROM submission s \
                                    WHERE s.user_id = c.user_id \
                                      AND (c.contest_id IS NULL OR s.contest_id = c.contest_id) \
                                    ORDER BY s.created_at DESC LIMIT 1) ls ON TRUE \
                 WHERE {where_} \
                 ORDER BY c.last_at DESC, c.id DESC LIMIT ${limit} OFFSET ${offset}"
            ),
            values,
        ))
        .await?;
    rows.iter()
        .map(|row| Listed::from_query_result(row, ""))
        .collect()
}

/// The screenshot attached to issue `id`, if it has one.
pub async fn screenshot<C: ConnectionTrait>(
    db: &C,
    id: i64,
) -> Result<Option<(String, Vec<u8>)>, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT content_type, data FROM client_issue_screenshot WHERE issue_id = $1",
            [id.into()],
        ))
        .await?;
    row.map(|row| Ok((row.try_get("", "content_type")?, row.try_get("", "data")?)))
        .transpose()
}

/// Marks issue `id` resolved by `by`. `false` when there is no such issue.
pub async fn resolve<C: ConnectionTrait>(db: &C, id: i64, by: i32) -> Result<bool, DbErr> {
    Ok(db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE client_issue SET resolved_at = COALESCE(resolved_at, NOW()), \
                 resolved_by = COALESCE(resolved_by, $2) WHERE id = $1",
            [id.into(), by.into()],
        ))
        .await?
        .rows_affected()
        > 0)
}

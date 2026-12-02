//! Per-user quotas on the authenticated endpoints that create rows: abuse
//! guards nobody typing reaches.
//!
//! Each quota is a fixed window per user, counted in Redis by
//! [`crate::services::window_quota::admit`]. A request takes its place in the
//! window before it does any work, so parallel requests can never all pass a
//! check made before any of them is stored, and a request refused later (by a
//! plugin hook or validation) still spends its place.

use std::time::Duration;

use crate::error::AppError;
use crate::services::window_quota;

/// The window every per-user quota counts over.
const WINDOW: Duration = Duration::from_secs(60);

/// Clarifications and replies one participant may post per minute, together.
pub const CLARIFICATIONS_PER_MINUTE: u64 = 10;

/// Admit one submission or code run of `user_id`, or refuse it with
/// `RATE_LIMITED` past `limit_per_minute` of them together
/// (`submission.rate_limit_per_minute`; `0` turns the quota off).
pub async fn admit_work(mq: &mq::Mq, user_id: i32, limit_per_minute: u32) -> Result<(), AppError> {
    if limit_per_minute == 0 {
        return Ok(());
    }
    window_quota::admit(
        mq,
        &format!("work:user:{user_id}"),
        u64::from(limit_per_minute),
        WINDOW,
    )
    .await
}

/// Admit one clarification or reply posted by `user_id`, or refuse it with
/// `RATE_LIMITED` past [`CLARIFICATIONS_PER_MINUTE`].
pub async fn admit_clarification(mq: &mq::Mq, user_id: i32) -> Result<(), AppError> {
    window_quota::admit(
        mq,
        &format!("clarification:user:{user_id}"),
        CLARIFICATIONS_PER_MINUTE,
        WINDOW,
    )
    .await
}

/// Issues one user's browser may send per minute, repeats that only fold
/// included, so no loop in a page drives unbounded writes.
pub const CLIENT_ISSUES_PER_MINUTE: u64 = 60;

/// Technical problems one user may report per minute. Reports have their own
/// window, so a page that floods crashes never spends a user's report.
pub const REPORTS_PER_MINUTE: u64 = 5;

/// Admit one issue `user_id`'s browser sends (`report` if the user reported
/// it themselves), or refuse it with `RATE_LIMITED` past
/// [`CLIENT_ISSUES_PER_MINUTE`] or [`REPORTS_PER_MINUTE`].
pub async fn admit_client_issue(mq: &mq::Mq, user_id: i32, report: bool) -> Result<(), AppError> {
    let (key, limit) = if report {
        (format!("client-report:user:{user_id}"), REPORTS_PER_MINUTE)
    } else {
        (
            format!("client-issue:user:{user_id}"),
            CLIENT_ISSUES_PER_MINUTE,
        )
    };
    window_quota::admit(mq, &key, limit, WINDOW).await
}

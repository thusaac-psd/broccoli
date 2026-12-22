//! Response shapes of a contest's attendance
//! (`handlers::contest::attendance`).

use chrono::{DateTime, Utc};
use sea_orm::FromQueryResult;
use serde::Serialize;

/// A participant who has not signed in.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, FromQueryResult, utoipa::ToSchema)]
pub struct AbsentParticipant {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    /// The room staff gave them, if any.
    pub room: Option<String>,
    /// The seat staff gave them, if any.
    pub seat: Option<String>,
}

/// Who has turned up for a contest.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, utoipa::ToSchema)]
pub struct ContestAttendance {
    /// A participant signed in since then counts as present.
    pub since: DateTime<Utc>,
    pub participants: i64,
    pub absent_count: i64,
    /// The absent, by room and seat; at most 200.
    pub absent: Vec<AbsentParticipant>,
}

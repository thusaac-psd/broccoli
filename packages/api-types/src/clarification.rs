//! Contest clarification types.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateClarificationRequest {
    #[schema(example = "Is the input guaranteed to be sorted?")]
    pub content: String,
    #[schema(example = "question")]
    pub clarification_type: String,
    #[schema(example = 7)]
    pub recipient_id: Option<i32>,
    #[schema(example = false)]
    pub is_public: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClarificationReplyResponse {
    #[schema(example = 1)]
    pub id: i32,
    /// Null when the reply is the asker's own and the viewer may not see who
    /// asked (see `ClarificationResponse::author_id`).
    #[schema(example = 42)]
    pub author_id: Option<i32>,
    #[schema(example = "admin")]
    pub author_name: Option<String>,
    pub content: String,
    #[schema(example = true)]
    pub is_public: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClarificationResponse {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = 1)]
    pub contest_id: i32,
    /// Null on a question shown to a contestant who did not ask it: a
    /// question answered for everyone does not say who asked it. The asker
    /// and contest staff always see it.
    #[schema(example = 101)]
    pub author_id: Option<i32>,
    #[schema(example = "alice")]
    pub author_name: Option<String>,
    pub content: String,
    #[schema(example = "question")]
    pub clarification_type: String,
    pub recipient_id: Option<i32>,
    pub recipient_name: Option<String>,
    #[schema(example = false)]
    pub is_public: bool,

    pub replies: Vec<ClarificationReplyResponse>,

    pub resolved: bool,
    pub resolved_at: Option<DateTime<Utc>>,
    /// Null as well when the asker resolved the question and the viewer may
    /// not see who asked.
    pub resolved_by: Option<i32>,
    pub resolved_by_name: Option<String>,

    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClarificationListResponse {
    pub data: Vec<ClarificationResponse>,
}

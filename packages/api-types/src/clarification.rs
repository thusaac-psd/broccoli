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
    /// The contest problem it is about; omitted for the contest in general.
    #[schema(example = 12)]
    pub problem_id: Option<i32>,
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
    /// The author's display name (a contestant's team name), shown and
    /// hidden with `author_name`.
    #[schema(example = "Admin")]
    pub author_display_name: Option<String>,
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
    /// The author's username (the account id).
    #[schema(example = "alice")]
    pub author_name: Option<String>,
    /// The author's display name (a contestant's team name), shown and
    /// hidden with `author_name`.
    #[schema(example = "Team Alice")]
    pub author_display_name: Option<String>,
    pub content: String,
    #[schema(example = "question")]
    pub clarification_type: String,
    pub recipient_id: Option<i32>,
    pub recipient_name: Option<String>,
    pub recipient_display_name: Option<String>,
    #[schema(example = false)]
    pub is_public: bool,

    pub replies: Vec<ClarificationReplyResponse>,

    pub resolved: bool,
    pub resolved_at: Option<DateTime<Utc>>,
    /// Null as well when the asker resolved the question and the viewer may
    /// not see who asked.
    pub resolved_by: Option<i32>,
    pub resolved_by_name: Option<String>,

    /// The contest problem it is about; `None` for the contest in general.
    #[schema(example = 12)]
    pub problem_id: Option<i32>,
    /// The judge answering it right now. Shown only to staff.
    pub claimed_by: Option<i32>,
    pub claimed_by_name: Option<String>,
    pub claimed_at: Option<DateTime<Utc>>,
    /// When staff pinned this announcement on top of the Q&A; null while it
    /// is not pinned. Pinned announcements list before everything else, the
    /// most recently pinned first.
    pub pinned_at: Option<DateTime<Utc>>,

    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClarificationListResponse {
    pub data: Vec<ClarificationResponse>,
}

/// One answer sent to several questions at once.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AnswerClarificationsRequest {
    /// The questions to answer, 1 to 100 of them, all in this contest.
    #[schema(example = json!([3, 5, 8]))]
    pub clarification_ids: Vec<i32>,
    #[schema(example = "Yes, N can be 1.")]
    pub content: String,
    /// Publish the answer to every participant. It is published once, under
    /// the earliest of the questions; the other askers get it privately.
    #[serde(default)]
    pub publish: bool,
    /// Mark every question answered (resolved).
    #[serde(default)]
    pub resolve: bool,
}

/// Claim a question to answer it, or release it.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClaimClarificationRequest {
    #[schema(example = true)]
    pub claimed: bool,
    /// Claim it even while another judge holds it. Without this, a question
    /// another judge claimed in the last few minutes stays theirs, and the
    /// answer says who holds it.
    #[serde(default)]
    #[schema(example = false)]
    pub take_over: bool,
}

/// Whether an announcement should be pinned. A desired state, not a flip,
/// so a double click or a retry leaves it as asked.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PinClarificationRequest {
    #[schema(example = true)]
    pub pinned: bool,
}

/// A canned reply a contest's judges share.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClarificationTemplateResponse {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = "Constraints are as stated")]
    pub title: String,
    #[schema(example = "All constraints are as stated in the problem statement.")]
    pub content: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClarificationTemplateListResponse {
    pub data: Vec<ClarificationTemplateResponse>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateClarificationTemplateRequest {
    #[schema(example = "Constraints are as stated")]
    pub title: String,
    #[schema(example = "All constraints are as stated in the problem statement.")]
    pub content: String,
}

/// A judge, as the judge assignments name one.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClarificationJudge {
    #[schema(example = 4)]
    pub user_id: i32,
    #[schema(example = "setter_alice")]
    pub username: String,
    #[schema(example = "Alice")]
    pub display_name: String,
}

/// The judges assigned to one problem of the contest.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ProblemJudges {
    #[schema(example = 12)]
    pub problem_id: i32,
    pub judges: Vec<ClarificationJudge>,
}

/// Who answers the questions about which problem of a contest.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ClarificationJudgesResponse {
    /// Each problem with judges assigned, in the contest's order. A judge
    /// assigned to any problem answers only the questions about their
    /// problems and the general ones; a judge assigned to none answers every
    /// question.
    pub problems: Vec<ProblemJudges>,
    /// Every account that holds `contest:manage`, by username: who can be
    /// assigned.
    pub candidates: Vec<ClarificationJudge>,
    /// The problems the caller is assigned, empty when they answer every
    /// question.
    #[schema(example = json!([12]))]
    pub mine: Vec<i32>,
    /// Whether the caller may change the assignments: a judge assigned to no
    /// problem of the contest.
    pub can_assign: bool,
}

/// The judges to answer the questions about one problem, replacing those
/// assigned before. Empty clears the problem's judges.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SetProblemJudgesRequest {
    /// At most 50 accounts, each holding `contest:manage`.
    #[schema(example = json!([4, 9]))]
    pub user_ids: Vec<i32>,
}

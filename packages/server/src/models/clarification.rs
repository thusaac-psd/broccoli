use serde::Deserialize;

use crate::error::AppError;
pub use broccoli_api_types::clarification::{
    AnswerClarificationsRequest, ClaimClarificationRequest, ClarificationJudge,
    ClarificationJudgesResponse, ClarificationListResponse, ClarificationReplyResponse,
    ClarificationResponse, ClarificationTemplateListResponse, ClarificationTemplateResponse,
    CreateClarificationRequest, CreateClarificationTemplateRequest, PinClarificationRequest,
    ProblemJudges, SetProblemJudgesRequest,
};

/// The visibility a reply should have. A desired state, not a flip, so two
/// judges publishing at once, a double click or a retry all leave it public.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct SetReplyPublicRequest {
    #[schema(example = true)]
    pub is_public: bool,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ReplyClarificationRequest {
    #[schema(example = "Yes, the input is always sorted in ascending order.")]
    pub content: String,
    #[schema(example = true)]
    pub is_public: bool,
    /// Mark the thread answered (resolved) with this reply. Honored for staff
    /// and the question's author, the two who may resolve a thread.
    #[serde(default)]
    #[schema(example = true)]
    pub resolve: bool,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ResolveClarificationRequest {
    #[schema(example = true)]
    pub resolved: bool,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ClarificationListQuery {
    #[param(example = "question")]
    pub r#type: Option<String>,
}

/// The longest question, announcement, answer or reply, in characters.
pub const MESSAGE_MAX_CHARS: usize = 10_000;

/// How long a judge's claim on a question holds without activity, in
/// seconds. A judge who closed the desk mid-answer leaves the claim behind,
/// and past this the question is free again.
pub const CLAIM_LAPSE_SECS: i64 = 600;

const VALID_TYPES: &[&str] = &["announcement", "question", "direct_message"];

pub fn validate_create_clarification(req: &CreateClarificationRequest) -> Result<(), AppError> {
    let content = req.content.trim();
    if content.is_empty() || content.chars().count() > MESSAGE_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "Content must be 1 – {MESSAGE_MAX_CHARS} characters"
        )));
    }
    if !VALID_TYPES.contains(&req.clarification_type.as_str()) {
        return Err(AppError::Validation(format!(
            "Invalid clarification_type '{}'. Must be one of: {}",
            req.clarification_type,
            VALID_TYPES.join(", ")
        )));
    }
    if req.clarification_type == "direct_message" && req.recipient_id.is_none() {
        return Err(AppError::Validation(
            "recipient_id is required for direct_message".into(),
        ));
    }
    Ok(())
}

/// The most questions one answer may go to at once.
pub const ANSWER_MANY_MAX: usize = 100;

fn validate_content(content: &str, what: &str) -> Result<(), AppError> {
    let content = content.trim();
    if content.is_empty() || content.chars().count() > MESSAGE_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "{what} must be 1 – {MESSAGE_MAX_CHARS} characters"
        )));
    }
    Ok(())
}

pub fn validate_answer_clarifications(req: &AnswerClarificationsRequest) -> Result<(), AppError> {
    validate_content(&req.content, "Answer content")?;
    if req.clarification_ids.is_empty() || req.clarification_ids.len() > ANSWER_MANY_MAX {
        return Err(AppError::Validation(format!(
            "clarification_ids must name 1 – {ANSWER_MANY_MAX} questions"
        )));
    }
    Ok(())
}

/// The longest title a canned reply may have, in characters.
pub const TEMPLATE_TITLE_MAX_CHARS: usize = 80;

pub fn validate_template(req: &CreateClarificationTemplateRequest) -> Result<(), AppError> {
    let title = req.title.trim();
    if title.is_empty() || title.chars().count() > TEMPLATE_TITLE_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "Title must be 1 – {TEMPLATE_TITLE_MAX_CHARS} characters"
        )));
    }
    validate_content(&req.content, "Content")
}

pub fn validate_reply_clarification(req: &ReplyClarificationRequest) -> Result<(), AppError> {
    let content = req.content.trim();
    if content.is_empty() || content.chars().count() > MESSAGE_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "Reply content must be 1 – {MESSAGE_MAX_CHARS} characters"
        )));
    }
    Ok(())
}

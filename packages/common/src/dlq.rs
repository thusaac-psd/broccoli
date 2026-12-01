use broccoli_api_types::error::HostCode;
use serde::{Deserialize, Serialize};

use crate::retry::RetryAttempt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DlqErrorCode {
    MaxRetriesExceeded,
    /// The queue handed the task out more than `mq::MAX_DELIVERIES` times:
    /// every worker it reached died or wedged while holding it.
    RedeliveryExhausted,
    DeserializationError,
    StuckJob,
    DispatchRetryExhausted,
    /// A rejudge ended in a system error that stands, so it replaced
    /// nothing: the submission keeps the result it had.
    RejudgeFailed,
}

impl DlqErrorCode {
    /// The host code this dead letter is recorded under.
    pub fn code(&self) -> HostCode {
        match self {
            Self::MaxRetriesExceeded => HostCode::MaxRetriesExceeded,
            Self::RedeliveryExhausted => HostCode::RedeliveryExhausted,
            Self::DeserializationError => HostCode::DeserializationError,
            Self::StuckJob => HostCode::StuckJob,
            Self::DispatchRetryExhausted => HostCode::DispatchRetryExhausted,
            Self::RejudgeFailed => HostCode::RejudgeFailed,
        }
    }

    pub fn as_str(&self) -> &'static str {
        self.code().as_str()
    }
}

impl std::fmt::Display for DlqErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DlqMessageType {
    OperationTask,
    StuckSubmission,
    StuckCodeRun,
    StuckSubmissionJudgement,
    /// A background hook event that did not reach every hook plugin it is
    /// for within its attempts.
    HookEvent,
}

impl DlqMessageType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OperationTask => "operation_task",
            Self::StuckSubmission => "stuck_submission",
            Self::StuckCodeRun => "stuck_code_run",
            Self::StuckSubmissionJudgement => "stuck_submission_judgement",
            Self::HookEvent => "hook_event",
        }
    }
}

impl std::fmt::Display for DlqMessageType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl std::str::FromStr for DlqMessageType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "operation_task" => Ok(Self::OperationTask),
            "stuck_submission" => Ok(Self::StuckSubmission),
            "stuck_code_run" => Ok(Self::StuckCodeRun),
            "stuck_submission_judgement" => Ok(Self::StuckSubmissionJudgement),
            "hook_event" => Ok(Self::HookEvent),
            _ => Err(format!(
                "Invalid message_type '{}'. Must be 'operation_task', 'stuck_submission', 'stuck_code_run', 'stuck_submission_judgement', or 'hook_event'",
                s
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DlqEnvelope {
    pub message_id: String,
    pub message_type: DlqMessageType,
    pub submission_id: Option<i32>,
    pub payload: serde_json::Value,
    pub error_code: DlqErrorCode,
    pub error_message: String,
    pub retry_history: Vec<RetryAttempt>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dlq_message_type_round_trips_all_public_values() {
        let cases = [
            (DlqMessageType::OperationTask, "operation_task"),
            (DlqMessageType::StuckSubmission, "stuck_submission"),
            (DlqMessageType::StuckCodeRun, "stuck_code_run"),
            (
                DlqMessageType::StuckSubmissionJudgement,
                "stuck_submission_judgement",
            ),
            (DlqMessageType::HookEvent, "hook_event"),
        ];

        for (message_type, value) in cases {
            assert_eq!(message_type.as_str(), value);
            assert_eq!(message_type.to_string(), value);
            assert_eq!(value.parse::<DlqMessageType>().unwrap(), message_type);
        }
    }

    #[test]
    fn dlq_message_type_validation_names_all_allowed_values() {
        let err = "invalid".parse::<DlqMessageType>().unwrap_err();

        assert!(err.contains("operation_task"));
        assert!(err.contains("stuck_submission"));
        assert!(err.contains("stuck_code_run"));
        assert!(err.contains("stuck_submission_judgement"));
    }
}

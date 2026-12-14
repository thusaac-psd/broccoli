//! The REST API types the harness sends and reads, from the server's own
//! definitions in [`broccoli_api_types`].

pub use broccoli_api_types::attachment::{AttachmentListResponse, AttachmentResponse};
pub use broccoli_api_types::auth::{LoginRequest, LoginResponse};
pub use broccoli_api_types::clarification::{ClarificationResponse, CreateClarificationRequest};
pub use broccoli_api_types::code_run::{CodeRunResponse, CustomTestCaseInput, RunCodeRequest};
pub use broccoli_api_types::contest::{
    AddContestProblemRequest, AssignSeatsRequest, AssignSeatsResponse, BulkAddParticipantsRequest,
    BulkAddParticipantsResponse, ContestProblemResponse, ContestResponse, CreateContestRequest,
    CreateUserEntry, SeatAssignment,
};
pub use broccoli_api_types::dlq::DlqStatsResponse;
pub use broccoli_api_types::error::ErrorBody;
pub use broccoli_api_types::plugin::RegistriesResponse;
pub use broccoli_api_types::problem::{
    CreateProblemRequest, CreateTestCaseRequest, ProblemResponse, TestCaseListItem,
    TestCaseListResponse, TestCaseResponse,
};
pub use broccoli_api_types::submission::{
    CreateSubmissionRequest, JudgeResultResponse, SubmissionFileDto, SubmissionListResponse,
    SubmissionResponse, TestCaseResultResponse,
};
pub use broccoli_api_types::visibility::Withheld;
pub use broccoli_api_types::{SubmissionStatus, Verdict};

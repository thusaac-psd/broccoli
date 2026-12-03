//! Problem, test case and sample types.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub use broccoli_types::types::SampleCheck;

/// A body the server keeps in storage (test case input and expected output),
/// as a response carries it. Content the store no longer holds is
/// [`StoredText::MissingFromStorage`], never an empty text, so a reader
/// cannot take lost content for an empty body and the rest of the response
/// still answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum StoredText {
    /// The body as text; a preview may end in "… (truncated)".
    Text { text: String },
    /// The body is binary (not UTF-8, or holds a NUL): it is judged byte
    /// for byte but has no text form, so none is sent.
    Binary,
    /// The store holds nothing under the body's hash.
    MissingFromStorage,
}

impl StoredText {
    /// The text, when there is one.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text { text } => Some(text),
            Self::Binary | Self::MissingFromStorage => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateProblemRequest {
    #[schema(example = "Two Sum")]
    pub title: String,
    #[schema(example = "Given an array of integers `nums` and an integer `target`...")]
    pub content: String,
    #[schema(example = 1000)]
    pub time_limit: i32,
    #[schema(example = 262144)]
    pub memory_limit: i32,
    #[schema(example = "batch")]
    pub problem_type: String,
    /// How a solution's output is compared with the expected output. When
    /// omitted, the default the checker plugins declare (see
    /// `RegistriesResponse::default_checker_format`); required when there is
    /// none.
    #[serde(default)]
    #[schema(example = "lines")]
    pub checker_format: Option<String>,
    /// Contest type that judges submissions made outside any contest.
    /// Required: the server never picks one, because any "first registered"
    /// choice depends on plugin names and can land on a tournament format that
    /// makes no sense for practice.
    #[schema(example = "my-contest-type")]
    pub default_contest_type: String,
    #[schema(example = false)]
    pub show_test_details: Option<bool>,
    #[schema(example = false)]
    pub is_public: Option<bool>,
    #[schema(example = json!({"cpp": ["solution.cpp"], "java": ["Main.java"]}))]
    pub submission_format: Option<std::collections::HashMap<String, Vec<String>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ProblemResponse {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = "Two Sum")]
    pub title: String,
    #[schema(example = "Given an array of integers...")]
    pub content: String,
    #[schema(example = 1000)]
    pub time_limit: i32,
    #[schema(example = 262144)]
    pub memory_limit: i32,
    #[schema(example = "batch")]
    pub problem_type: String,
    #[schema(example = "lines")]
    pub checker_format: String,
    #[schema(example = "my-contest-type")]
    pub default_contest_type: String,
    #[schema(example = false)]
    pub show_test_details: bool,
    #[schema(example = false)]
    pub is_public: bool,
    #[schema(example = json!({"cpp": ["solution.cpp"], "java": ["Main.java"]}))]
    pub submission_format: Option<std::collections::HashMap<String, Vec<String>>>,
    pub samples: Vec<SampleTestCaseMeta>,
    #[schema(example = "2025-09-01T08:00:00Z")]
    pub created_at: DateTime<Utc>,
    #[schema(example = "2025-09-01T08:30:00Z")]
    pub updated_at: DateTime<Utc>,
    /// What keeps `default_contest_type`, the type of a practice submission
    /// or code run, from being served, if anything: such a submission is
    /// refused until it is.
    pub plugin_outage: Option<crate::visibility::PluginOutage>,
    /// The plugin that keeps a new submission or code run of this problem
    /// from running in any language, in the contest type the response is
    /// read under (the contest's, or `default_contest_type` on its own), if
    /// anything: such work is refused until a provider is enabled. Once no
    /// language is left open, it is the first closed language's plugin.
    pub closed_by: Option<crate::visibility::ClosedBy>,
    /// The languages whose work is refused while the rest stay open, each
    /// with the plugin that closes it, sorted by language.
    pub closed_languages: Vec<crate::visibility::ClosedLanguage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SampleTestCaseMeta {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = 12)]
    pub input_size: usize,
    #[schema(example = 4)]
    pub output_size: usize,
    #[schema(example = "The sample demonstrates the smallest non-empty input.")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateTestCaseRequest {
    #[schema(example = "4\n2 7 11 15\n9")]
    pub input: String,
    #[schema(example = "0 1")]
    pub expected_output: String,
    #[schema(example = 10)]
    pub score: i32,
    #[schema(example = true)]
    pub is_sample: bool,
    #[schema(example = 0)]
    pub position: Option<i32>,
    #[schema(example = "Basic case")]
    pub description: Option<String>,
    #[schema(value_type = Option<String>, example = "sample_01")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TestCaseResponse {
    #[schema(example = 1)]
    pub id: i32,
    /// The whole input. An editor leaves a binary or missing one as it is.
    pub input: StoredText,
    /// The whole expected output, like [`Self::input`].
    pub expected_output: StoredText,
    #[schema(example = 12)]
    pub input_size: usize,
    #[schema(example = 4)]
    pub output_size: usize,
    #[schema(example = "4\n2 7 11 15\n9")]
    pub input_preview: String,
    #[schema(example = "0 1")]
    pub output_preview: String,
    #[schema(example = 10)]
    pub score: i32,
    #[schema(example = "Basic case")]
    pub description: Option<String>,
    #[schema(example = "sample_01")]
    pub label: String,
    #[schema(example = true)]
    pub is_sample: bool,
    #[schema(example = 0)]
    pub position: i32,
    #[schema(example = 1)]
    pub problem_id: i32,
    #[schema(example = "2025-09-01T09:00:00Z")]
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[cfg_attr(feature = "sea-orm", derive(sea_orm::FromQueryResult))]
pub struct TestCaseListItem {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = 10)]
    pub score: i32,
    #[schema(example = "Basic case")]
    pub description: Option<String>,
    #[schema(example = "sample_01")]
    pub label: String,
    #[schema(example = true)]
    pub is_sample: bool,
    #[schema(example = 0)]
    pub position: i32,
    #[schema(example = "4\n2 7 11 15\n9")]
    pub input_preview: String,
    #[schema(example = "0 1")]
    pub output_preview: String,
    #[schema(example = 1)]
    pub problem_id: i32,
    #[schema(example = "2025-09-01T09:00:00Z")]
    pub created_at: DateTime<Utc>,
}

/// One page of a problem's test cases, in position order.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TestCaseListResponse {
    pub data: Vec<TestCaseListItem>,
    pub pagination: crate::shared::Pagination,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ProblemSamplesResponse {
    pub samples: Vec<SampleCase>,
    /// How the problem's samples are checked, as its problem type's
    /// evaluator declared: a client checks them locally only for
    /// `stdio_diff`.
    pub sample_check: SampleCheck,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SampleCase {
    pub input: StoredText,
    pub output: StoredText,
    /// Optional markdown note explaining this sample (author-written).
    pub description: Option<String>,
}

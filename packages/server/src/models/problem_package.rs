//! Request and response shapes of the problem package routes
//! (`/problem-packages`).

use std::collections::BTreeMap;

use broccoli_server_sdk::types::PackageNoteLevel;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

/// A package format a plugin reads, named by the plugin and the format's id.
/// Its name and export hint are the plugin's translations
/// `<plugin_id>.packageFormat.<id>.title` and `.hint`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
pub struct PackageFormatRef {
    #[schema(example = "my-formats")]
    pub plugin_id: String,
    #[schema(example = "polygon")]
    pub id: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PackageFormatListResponse {
    /// The formats this server reads now, by plugin id, then format id.
    pub formats: Vec<PackageFormatRef>,
}

/// Which format to read a staged package as: `<plugin_id>/<id>`. When
/// absent, the first format that recognizes the package.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PackageFormatQuery {
    #[param(example = "my-formats/polygon")]
    pub format: Option<String>,
}

/// What a note on a package is about: the host's own checks (`source` is
/// null, `key` a host translation key) or the format plugin's (`source` is
/// its id, `key` one of its translation keys).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PackageNoteView {
    pub level: PackageNoteLevel,
    pub source: Option<String>,
    pub key: String,
    pub params: BTreeMap<String, String>,
    /// The note in English, shown when no translation has the key.
    pub message: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PackageStatementView {
    #[schema(example = "en")]
    pub language: String,
    pub title: String,
    /// The statement as the problem will show it, in Markdown.
    pub content: String,
}

/// One group of test cases (a subtask), or the tests in no group.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PackageTestGroupView {
    /// The group's name; null for tests in no group.
    pub name: Option<String>,
    pub tests: usize,
    pub samples: usize,
    pub score: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PackageConfigView {
    pub plugin_id: String,
    pub namespace: String,
    /// Whether the import writes it: false when no plugin this server serves
    /// declares the namespace at the problem scope (a note says so).
    pub applied: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PackageAdditionalFileView {
    pub language: String,
    pub filename: String,
}

/// What a staged package holds and how it would import, for review.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PackagePreview {
    /// The staged package; name it to read it again or import it.
    #[schema(example = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08")]
    pub package: String,
    /// The format it was read as; null when no format recognizes it.
    pub format: Option<PackageFormatRef>,
    /// Every format that recognizes it, the one it was read as among them.
    pub candidates: Vec<PackageFormatRef>,
    pub title: String,
    pub statements: Vec<PackageStatementView>,
    pub time_limit_ms: Option<i32>,
    pub memory_limit_kb: Option<i32>,
    pub problem_type: Option<String>,
    pub checker_format: Option<String>,
    pub checker_files: Vec<String>,
    pub test_count: usize,
    pub sample_count: usize,
    pub test_groups: Vec<PackageTestGroupView>,
    pub attachments: Vec<String>,
    pub additional_files: Vec<PackageAdditionalFileView>,
    pub configs: Vec<PackageConfigView>,
    /// The notes, errors first.
    pub notes: Vec<PackageNoteView>,
    /// Whether it can import: it was recognized and no note is an error.
    pub importable: bool,
}

/// How to preview a staged package again.
#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct PreviewPackageRequest {
    /// The format to read it as (`<plugin_id>/<id>`); the first that
    /// recognizes it when absent.
    #[serde(default)]
    #[schema(example = "my-formats/polygon")]
    pub format: Option<String>,
}

/// How to import a staged package.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ImportPackageRequest {
    /// The format to read it as (`<plugin_id>/<id>`); the first that
    /// recognizes it when absent.
    #[serde(default)]
    pub format: Option<String>,
    /// The statement to use, by language; the package's first when absent
    /// or not among its statements.
    #[serde(default)]
    pub statement_language: Option<String>,
    /// The problem type when the package names none.
    #[serde(default)]
    pub problem_type: Option<String>,
    /// The contest type that judges practice submissions.
    #[schema(example = "my-contest-type")]
    pub default_contest_type: String,
}

/// A package to stage.
#[derive(axum_typed_multipart::TryFromMultipart, ToSchema)]
pub struct StagePackageRequest {
    /// The package's ZIP archive, streamed to a temporary file.
    #[form_data(limit = "unlimited")]
    #[schema(value_type = String, format = Binary)]
    pub file: axum_typed_multipart::FieldData<tempfile::NamedTempFile>,
}

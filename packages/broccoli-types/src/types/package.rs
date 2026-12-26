//! What a problem package format plugin reads and answers
//! (`[package_formats.<id>]`, [`crate::manifest::PackageFormat`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What the host hands a format's `analyze` function: every file of the
/// package, and the text of the ones the format reads.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageAnalyzeInput {
    /// The format's id, the key under `[package_formats]`.
    pub format: String,
    /// Every regular file of the package, by path relative to its root
    /// (`/`-separated, never `..`), in path order.
    pub files: Vec<PackageEntry>,
    /// The text of each file a [`crate::manifest::PackageFormat::read`]
    /// pattern matches, by path. A file that is not UTF-8 is read with each
    /// invalid sequence replaced by U+FFFD. The host leaves out files past
    /// its size limits and says so in a note of its own.
    pub texts: BTreeMap<String, String>,
}

impl PackageAnalyzeInput {
    /// Whether the package holds a file at `path`.
    pub fn has(&self, path: &str) -> bool {
        self.files
            .binary_search_by(|entry| entry.path.as_str().cmp(path))
            .is_ok()
    }

    /// The text of `path`, when the format reads it.
    pub fn text(&self, path: &str) -> Option<&str> {
        self.texts.get(path).map(String::as_str)
    }
}

/// One file of a package.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageEntry {
    pub path: String,
    pub size: u64,
}

/// In a [`PackagePlan`]'s config value, an object `{"$package_text": path}`
/// stands for the text of that package file: the host puts the file's text
/// in its place before it writes the config.
pub const PACKAGE_TEXT: &str = "$package_text";

/// In a [`PackagePlan`]'s config value, an object `{"$package_blob": path}`
/// stands for that package file stored as a blob: the host stores the file
/// and puts its content hash in its place (for a `blob-ref` item's `hash`).
pub const PACKAGE_BLOB: &str = "$package_blob";

/// A link or image in a [`PackageStatement`] whose URL is `package:<path>`
/// names one of the plan's [`PackagePlan::attachments`]: the host links it
/// to the attachment it creates from that file.
pub const PACKAGE_LINK_SCHEME: &str = "package:";

/// What a package holds, as a problem: the plugin's answer to
/// `analyze`. Everything it names by path is a file of the package; the
/// host refuses a plan that names a file the package does not hold.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PackagePlan {
    /// The problem's title when no statement gives one.
    pub title: String,
    /// The statements, one per language, the preferred first. The setter
    /// picks one; a problem holds one statement.
    #[serde(default)]
    pub statements: Vec<PackageStatement>,
    /// CPU time limit per test, in milliseconds.
    #[serde(default)]
    pub time_limit_ms: Option<i32>,
    /// Memory limit, in KiB.
    #[serde(default)]
    pub memory_limit_kb: Option<i32>,
    /// The problem type the package needs; the setter's choice when absent.
    #[serde(default)]
    pub problem_type: Option<String>,
    /// The checker format the package needs; the server's default when
    /// absent.
    #[serde(default)]
    pub checker_format: Option<String>,
    /// The checker's source files, stored in the checker source namespace of
    /// the plugin that provides [`PackagePlan::checker_format`], the primary
    /// file first.
    #[serde(default)]
    pub checker_source: Vec<PackageFile>,
    /// The test cases, in order.
    #[serde(default)]
    pub tests: Vec<PackageTest>,
    /// Files the statements link to (images, a PDF statement), stored as
    /// the problem's attachments.
    #[serde(default)]
    pub attachments: Vec<PackageFile>,
    /// Files compiled with contestants' submissions (graders, headers).
    #[serde(default)]
    pub additional_files: Vec<PackageAdditionalFile>,
    /// Problem-scope configs of plugins (an interactor's settings, subtasks),
    /// written through the plugins' own schemas and checks.
    #[serde(default)]
    pub configs: Vec<PackageConfig>,
    /// What the setter should know about the package: what was mapped how,
    /// what could not be, and what keeps it from importing.
    #[serde(default)]
    pub notes: Vec<PackageNote>,
}

/// One statement of a package.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageStatement {
    /// A BCP 47 tag (`en`, `zh-CN`, `ru`).
    pub language: String,
    pub title: String,
    /// Markdown, with math between `$` signs as the problem page renders it.
    pub content: String,
}

/// A file of the package and the name it takes on the problem.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageFile {
    pub path: String,
    pub filename: String,
}

/// One test case of a package.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageTest {
    pub label: String,
    /// The input file's path.
    pub input: String,
    /// The expected output file's path; an empty expected output when
    /// absent (an interactive problem's tests often have none).
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub sample: bool,
    #[serde(default)]
    pub score: i32,
    /// The group (subtask) the test belongs to, by which the preview counts
    /// tests and points; the problem does not store it.
    #[serde(default)]
    pub group: Option<String>,
}

/// A file compiled with submissions in one language.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageAdditionalFile {
    pub path: String,
    pub language: String,
    /// Where the submission sees it (`grader.cpp`, `include/lib.h`).
    pub filename: String,
}

/// A problem-scope config of a plugin. `{"$package_text": path}` and
/// `{"$package_blob": path}` objects inside it stand for package files
/// ([`PACKAGE_TEXT`], [`PACKAGE_BLOB`]).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PackageConfig {
    pub plugin: String,
    pub namespace: String,
    pub config: serde_json::Value,
}

/// How much a [`PackageNote`] matters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PackageNoteLevel {
    /// How something was mapped.
    Info,
    /// Something the problem will lack or that the setter should check.
    Warning,
    /// Something that keeps the package from importing.
    Error,
}

/// A note on a package, shown in the setter's language: `key` is a
/// translation key under the plugin's id (`<plugin>.…`) with `params`, and
/// `message` the text shown when no translation has the key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageNote {
    pub level: PackageNoteLevel,
    pub key: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    pub message: String,
}

impl PackageNote {
    pub fn new(
        level: PackageNoteLevel,
        key: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            level,
            key: key.into(),
            params: BTreeMap::new(),
            message: message.into(),
        }
    }

    /// The note with `name` set to `value` among its params.
    pub fn with(mut self, name: &str, value: impl ToString) -> Self {
        self.params.insert(name.to_string(), value.to_string());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_input_finds_its_files_by_path() {
        let input = PackageAnalyzeInput {
            format: "f".into(),
            files: vec![
                PackageEntry {
                    path: "a/b".into(),
                    size: 1,
                },
                PackageEntry {
                    path: "c".into(),
                    size: 2,
                },
            ],
            texts: BTreeMap::from([("c".into(), "text".into())]),
        };
        assert!(input.has("a/b"));
        assert!(!input.has("a"));
        assert_eq!(input.text("c"), Some("text"));
        assert_eq!(input.text("a/b"), None);
    }

    #[test]
    fn a_plan_reads_with_only_a_title() {
        let plan: PackagePlan = serde_json::from_str(r#"{"title":"T"}"#).unwrap();
        assert_eq!(plan.title, "T");
        assert!(plan.tests.is_empty() && plan.notes.is_empty());
    }
}

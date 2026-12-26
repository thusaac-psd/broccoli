//! Problem packages: a ZIP another judge or a problem preparation system
//! exports (a Polygon package, a Kattis problem package, a CMS task), read by
//! the plugin that declares its format (`[package_formats.<id>]`) and
//! imported as a problem.
//!
//! The host knows no format. It unpacks the archive, finds the formats
//! whose `detect` files it holds, hands the chosen format's `analyze`
//! function the file listing and the text of the files the format reads,
//! and gets back a [`PackagePlan`]: the problem in the host's terms (a
//! statement, limits, a problem type and checker format, test cases and
//! files named by their paths in the package, and problem-scope configs of
//! plugins). The host checks the plan against the package and the plugins
//! this server serves, adds notes of its own to the plugin's, and imports it
//! through the same rules every write follows: the problem's keys must be
//! known, test data goes through a `TestDataEdit`, and every config passes
//! its namespace's schema and `validate` function (`write_config`). Test
//! data never passes through the plugin.
//!
//! A preview tries the import in a transaction it rolls back
//! ([`try_import`]), so it says what the import would.
//!
//! A package is staged in the blob store, by content hash, so the setter
//! reviews it and imports it without uploading it twice; every read of it
//! (a preview, an import) unpacks the stored archive and runs the analysis
//! again, so what imports is what the preview showed.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use broccoli_api_types::plugin::FieldError;
use broccoli_api_types::visibility::Provided;
use broccoli_server_sdk::types::{
    PACKAGE_BLOB, PACKAGE_LINK_SCHEME, PACKAGE_TEXT, PackageAnalyzeInput, PackageConfig,
    PackageEntry, PackageNoteLevel, PackagePlan, PackageStatement, PackageTest,
};
use common::storage::{BoxReader, ContentHash};
use plugin_core::manifest::{ConfigScope, PackageFormat};
use sea_orm::{ActiveModelTrait, ActiveValue::Set};
use uuid::Uuid;

use crate::entity::{additional_file, problem, problem_attachment};
use crate::error::AppError;
use crate::models::problem_package::{
    PackageAdditionalFileView, PackageConfigView, PackageFormatRef, PackageNoteView,
    PackagePreview, PackageStatementView, PackageTestGroupView,
};
use crate::plugin_lifecycle::ServedHere;
use crate::services::config_issues::{ConfigChecker, ConfigIssue, Subject, issues_of};
use crate::services::import_job::{ImportResult, Progress};
use crate::services::plugin_config::{
    ConfigChange, ConfigTarget, Reads, RowSettings, SchemaSource, check_schema, write_config,
};
use crate::services::test_data::{OnConfigBreak, TestDataEdit};
use crate::state::AppState;
use crate::upload_limits::{BULK_TEST_CASE_MAX_TOTAL_DECOMPRESSED_BYTES, LARGE_UPLOAD_LIMIT_BYTES};
use crate::utils::filename::{validate_flat_filename, validate_virtual_path};
use crate::utils::test_case_body::{PreparedTestCaseBody, StoredBody, TestCaseFile, new_test_case};
use crate::utils::zip_unpack::{UnpackBudget, entry_path, open_archive};

/// The largest file whose text a format reads; a larger one is listed only.
const MAX_TEXT_BYTES: u64 = 4 * 1024 * 1024;
/// The most text, over all files, handed to one analysis.
const MAX_TEXT_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
/// The largest file a package may hold, unpacked.
const MAX_FILE_BYTES: u64 = LARGE_UPLOAD_LIMIT_BYTES as u64;
/// The most a package may unpack to.
const MAX_TOTAL_BYTES: u64 = BULK_TEST_CASE_MAX_TOTAL_DECOMPRESSED_BYTES;

/// A time limit when the package states none, in milliseconds.
const DEFAULT_TIME_LIMIT_MS: i32 = 1000;
/// A memory limit when the package states none, in KiB.
const DEFAULT_MEMORY_LIMIT_KB: i32 = 262_144;

/// The name a staged package goes by for the setter who staged it: its
/// content hash and a MAC binding that hash to them. Preview and import
/// accept only a name made for the caller, so nobody reads or imports an
/// archive they did not stage, whatever hashes they know.
pub(crate) fn staged_name(state: &AppState, user_id: i32, hash: &ContentHash) -> String {
    let hex = hash.to_hex();
    use hmac::Mac;
    let mac = staged_mac(state, user_id, &hex).finalize().into_bytes();
    format!("{hex}.{}", hex::encode(&mac[..16]))
}

/// The package `name` names, when it was made for `user_id`.
pub(crate) fn staged_hash(state: &AppState, user_id: i32, name: &str) -> Option<ContentHash> {
    use hmac::Mac;
    let (hex, mac) = name.split_once('.')?;
    let mac = hex::decode(mac).ok()?;
    staged_mac(state, user_id, hex)
        .verify_truncated_left(&mac)
        .ok()?;
    ContentHash::from_hex(hex).ok()
}

fn staged_mac(state: &AppState, user_id: i32, hex: &str) -> hmac::Hmac<sha2::Sha256> {
    use hmac::Mac;
    let mut mac =
        hmac::Hmac::<sha2::Sha256>::new_from_slice(state.config.auth.jwt_secret.as_bytes())
            .expect("HMAC takes any key length");
    mac.update(b"problem-package\0");
    mac.update(user_id.to_string().as_bytes());
    mac.update(b"\0");
    mac.update(hex.as_bytes());
    mac
}

/// One package format a plugin this server serves reads.
#[derive(Debug, Clone)]
pub(crate) struct Format {
    pub(crate) plugin_id: String,
    pub(crate) id: String,
    pub(crate) spec: PackageFormat,
}

impl Format {
    pub(crate) fn as_ref(&self) -> PackageFormatRef {
        PackageFormatRef {
            plugin_id: self.plugin_id.clone(),
            id: self.id.clone(),
        }
    }

    fn named(&self, name: &str) -> bool {
        name.split_once('/')
            .is_some_and(|(plugin, id)| plugin == self.plugin_id && id == self.id)
    }
}

/// The package formats this server reads now: those declared by the plugins
/// it serves in the version the fleet published, by plugin id, then id.
pub(crate) fn formats(state: &AppState) -> Result<Vec<Format>, AppError> {
    let registry = state
        .plugins
        .get_registry()
        .read()
        .map_err(|_| AppError::Internal("plugin registry lock poisoned".into()))?;
    let mut formats: Vec<Format> = registry
        .iter()
        .filter(|(plugin_id, _)| {
            matches!(
                state.plugin_lifecycle.served_here(plugin_id),
                ServedHere::Published
            )
        })
        .flat_map(|(plugin_id, entry)| {
            entry
                .manifest
                .package_formats
                .iter()
                .map(|(id, spec)| Format {
                    plugin_id: plugin_id.clone(),
                    id: id.clone(),
                    spec: spec.clone(),
                })
        })
        .collect();
    formats.sort_by(|a, b| (&a.plugin_id, &a.id).cmp(&(&b.plugin_id, &b.id)));
    Ok(formats)
}

/// An unpacked view of a package archive: its files by path relative to the
/// package root. A package whose files all sit in one top-level directory is
/// rooted inside it.
pub(crate) struct Package {
    archive: zip::ZipArchive<std::fs::File>,
    /// Each file's index in the archive and unpacked size, by package path.
    files: BTreeMap<String, (usize, u64)>,
    /// What reading the package may unpack, counted as it really unpacks
    /// whatever the listing states.
    budget: UnpackBudget,
}

impl Package {
    /// Reads the archive's listing. Blocking.
    fn open(file: std::fs::File) -> Result<Self, AppError> {
        let mut archive = open_archive(file)?;
        let mut listed = Vec::new();
        let mut total: u64 = 0;
        for index in 0..archive.len() {
            let entry = archive
                .by_index_raw(index)
                .map_err(|e| AppError::Validation(format!("ZIP read error: {e}")))?;
            if entry.is_dir() {
                continue;
            }
            // A name that leaves the archive is never a package file.
            let Some(path) = entry_path(&entry) else {
                continue;
            };
            if path.split('/').any(|segment| segment == "__MACOSX")
                || path
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name == ".DS_Store")
            {
                continue;
            }
            if entry.size() > MAX_FILE_BYTES {
                return Err(AppError::Validation(format!(
                    "'{path}' unpacks past the {} MiB a package file may hold",
                    MAX_FILE_BYTES / (1024 * 1024)
                )));
            }
            total = total.saturating_add(entry.size());
            if total > MAX_TOTAL_BYTES {
                return Err(AppError::Validation(format!(
                    "The package unpacks past the {} MiB a package may hold",
                    MAX_TOTAL_BYTES / (1024 * 1024)
                )));
            }
            listed.push((path, index, entry.size()));
        }
        let root = single_root(listed.iter().map(|(path, _, _)| path.as_str()));
        let files = listed
            .into_iter()
            .map(|(path, index, size)| {
                let path = match &root {
                    Some(root) => path[root.len() + 1..].to_string(),
                    None => path,
                };
                (path, (index, size))
            })
            .collect();
        Ok(Self {
            archive,
            files,
            budget: UnpackBudget::new(MAX_FILE_BYTES, MAX_TOTAL_BYTES),
        })
    }

    fn has(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    /// The unpacked size of `path`, when the package holds it.
    fn size(&self, path: &str) -> Option<u64> {
        self.files.get(path).map(|(_, size)| *size)
    }

    fn listing(&self) -> Vec<PackageEntry> {
        self.files
            .iter()
            .map(|(path, (_, size))| PackageEntry {
                path: path.clone(),
                size: *size,
            })
            .collect()
    }

    /// The bytes of `path`, at most `limit` of them. Blocking.
    fn read(&mut self, path: &str, limit: u64) -> Result<Vec<u8>, AppError> {
        let (index, _) = *self
            .files
            .get(path)
            .ok_or_else(|| AppError::Validation(format!("The package holds no '{path}'")))?;
        let entry = self
            .archive
            .by_index(index)
            .map_err(|e| AppError::Validation(format!("ZIP read error at '{path}': {e}")))?;
        let mut bytes = Vec::new();
        self.budget.unpack(path, entry, &mut bytes, Some(limit))?;
        Ok(bytes)
    }

    /// The text of `path`, each invalid UTF-8 sequence replaced. Blocking.
    fn text(&mut self, path: &str, limit: u64) -> Result<String, AppError> {
        let bytes = self.read(path, limit)?;
        Ok(match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        })
    }

    /// `path` unpacked into a temporary file, so memory stays bounded
    /// whatever it holds. Blocking.
    fn extract(&mut self, path: &str) -> Result<TestCaseFile, AppError> {
        let (index, _) = *self
            .files
            .get(path)
            .ok_or_else(|| AppError::Validation(format!("The package holds no '{path}'")))?;
        let entry = self
            .archive
            .by_index(index)
            .map_err(|e| AppError::Validation(format!("ZIP read error at '{path}': {e}")))?;
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|e| AppError::Internal(format!("Failed to create a temporary file: {e}")))?;
        let size = self.budget.unpack(path, entry, &mut file, None)?;
        Ok(TestCaseFile { file, size })
    }
}

/// The one top-level directory every path sits in, if there is one and no
/// file sits at the top level.
fn single_root<'a>(mut paths: impl Iterator<Item = &'a str>) -> Option<String> {
    let first = paths.next()?;
    let (root, _) = first.split_once('/')?;
    paths
        .all(|path| path.split_once('/').is_some_and(|(top, _)| top == root))
        .then(|| root.to_string())
}

/// Runs `work` on the package off the async runtime (unpacking is blocking
/// I/O and decompression) and hands the package back with its answer.
async fn blocking<T: Send + 'static>(
    package: Package,
    work: impl FnOnce(&mut Package) -> Result<T, AppError> + Send + 'static,
) -> Result<(Package, T), AppError> {
    tokio::task::spawn_blocking(move || {
        let mut package = package;
        let answer = work(&mut package);
        answer.map(|answer| (package, answer))
    })
    .await
    .map_err(|e| AppError::Internal(format!("package unpacking task failed: {e}")))?
}

/// A staged package's archive, from the blob store, opened.
pub(crate) async fn open_staged(state: &AppState, hash: &ContentHash) -> Result<Package, AppError> {
    let archive = crate::services::import_job::fetch_archive(state, hash)
        .await
        .map_err(|e| match e {
            AppError::NotFound(_) => {
                AppError::NotFound("No package is staged under this name; upload it again".into())
            }
            other => other,
        })?;
    tokio::task::spawn_blocking(move || Package::open(archive))
        .await
        .map_err(|e| AppError::Internal(format!("package unpacking task failed: {e}")))?
}

/// Checks that `file` is a package archive this server could read, before
/// it is stored. Blocking.
pub(crate) fn check_archive(file: std::fs::File) -> Result<(), AppError> {
    Package::open(file).map(|_| ())
}

/// A package job's preview of the staged package `hash`, named for
/// `user_id`, as `format`.
pub(crate) async fn preview_job(
    state: &AppState,
    user_id: i32,
    hash: &ContentHash,
    format: Option<&str>,
) -> Result<ImportResult, AppError> {
    let package = open_staged(state, hash).await?;
    let (package, mut analysis) = analyze(state, package, format).await?;
    try_import(state, package, &mut analysis).await?;
    Ok(ImportResult::PackagePreview {
        preview: preview(staged_name(state, user_id, hash), &analysis),
    })
}

/// A package job's import of the staged package `hash` as a new problem.
pub(crate) async fn import_job(
    state: &AppState,
    hash: &ContentHash,
    format: Option<&str>,
    choices: ImportChoices,
    progress: &Progress,
) -> Result<ImportResult, AppError> {
    let package = open_staged(state, hash).await?;
    let (package, analysis) = analyze(state, package, format).await?;
    let model = import(state, package, analysis, choices, progress).await?;
    Ok(ImportResult::Problem {
        problem: crate::models::problem::problem_response(state, model).await?,
    })
}

/// A host note on a package, under the host's `packageImport.note.*` keys.
fn host_note(level: PackageNoteLevel, code: &str, message: String) -> PackageNoteView {
    PackageNoteView {
        level,
        source: None,
        key: format!("packageImport.note.{code}"),
        params: BTreeMap::new(),
        message,
    }
}

fn with(mut note: PackageNoteView, name: &str, value: impl ToString) -> PackageNoteView {
    note.params.insert(name.to_string(), value.to_string());
    note
}

/// What reading a package as one format found.
pub(crate) struct Analysis {
    pub(crate) format: Option<Format>,
    pub(crate) candidates: Vec<Format>,
    pub(crate) plan: PackagePlan,
    pub(crate) notes: Vec<PackageNoteView>,
    /// Which configs of the plan the import writes.
    applied: Vec<bool>,
}

impl Analysis {
    pub(crate) fn importable(&self) -> bool {
        self.format.is_some()
            && !self
                .notes
                .iter()
                .any(|n| n.level == PackageNoteLevel::Error)
    }
}

/// Reads `package` as the format `chosen` names (`<plugin_id>/<id>`), else
/// as the first format that recognizes it, and checks the plan its plugin
/// answers.
pub(crate) async fn analyze(
    state: &AppState,
    package: Package,
    chosen: Option<&str>,
) -> Result<(Package, Analysis), AppError> {
    let formats = formats(state)?;
    let candidates: Vec<Format> = formats
        .iter()
        .filter(|format| format.spec.detect.iter().any(|path| package.has(path)))
        .cloned()
        .collect();
    let format = match chosen {
        Some(name) => Some(
            formats
                .iter()
                .find(|format| format.named(name))
                .cloned()
                .ok_or_else(|| {
                    AppError::Validation(format!("No package format '{name}' is served here"))
                })?,
        ),
        None => candidates.first().cloned(),
    };
    let Some(format) = format else {
        let known: Vec<String> = formats
            .iter()
            .map(|f| format!("{}/{}", f.plugin_id, f.id))
            .collect();
        let note = host_note(
            PackageNoteLevel::Error,
            "unrecognized",
            "No package format this server reads recognizes this archive".into(),
        );
        return Ok((
            package,
            Analysis {
                format: None,
                candidates,
                plan: PackagePlan::default(),
                notes: vec![with(note, "formats", known.join(", "))],
                applied: Vec::new(),
            },
        ));
    };

    // The text of every file the format reads, within the limits.
    let spec = format.spec.clone();
    let (package, (texts, mut notes)) = blocking(package, move |package| {
        let mut texts = BTreeMap::new();
        let mut notes = Vec::new();
        let mut total = 0u64;
        let wanted: Vec<(String, u64)> = package
            .files
            .iter()
            .filter(|(path, _)| spec.reads(path))
            .map(|(path, (_, size))| (path.clone(), *size))
            .collect();
        for (path, size) in wanted {
            if size > MAX_TEXT_BYTES || total + size > MAX_TEXT_TOTAL_BYTES {
                notes.push(with(
                    host_note(
                        PackageNoteLevel::Warning,
                        "textTooLarge",
                        format!("'{path}' is too large to read, so it was left out"),
                    ),
                    "path",
                    &path,
                ));
                continue;
            }
            total += size;
            let text = package.text(&path, MAX_TEXT_BYTES)?;
            texts.insert(path, text);
        }
        Ok((texts, notes))
    })
    .await?;

    let input = PackageAnalyzeInput {
        format: format.id.clone(),
        files: package.listing(),
        texts,
    };
    let input = serde_json::to_vec(&input)
        .map_err(|e| AppError::Internal(format!("package analyze input: {e}")))?;
    let output = state
        .plugins
        .call_raw(
            &format.plugin_id,
            &format.spec.analyze,
            input,
            crate::interactive_call(),
        )
        .await
        .map_err(|e| {
            plugin_core::guest_log::about(
                &format.plugin_id,
                "A package analyze call failed",
                &format!("{}: {e}", format.spec.analyze),
            );
            AppError::from(e)
        })?;
    let mut plan: PackagePlan = serde_json::from_slice(&output).map_err(|e| {
        plugin_core::guest_log::about(
            &format.plugin_id,
            "A package analyze call answered a malformed plan",
            &e.to_string(),
        );
        AppError::Internal(format!(
            "plugin '{}' answered a malformed package plan",
            format.plugin_id
        ))
    })?;

    // The plugin's notes, in its own words: a key outside its id would show
    // a host string, or another plugin's, so it is dropped and the message
    // shows.
    let own = format!("{}.", format.plugin_id);
    for note in &plan.notes {
        notes.push(PackageNoteView {
            level: note.level,
            source: Some(format.plugin_id.clone()),
            key: if note.key.starts_with(&own) {
                note.key.clone()
            } else {
                String::new()
            },
            params: note.params.clone(),
            message: note.message.clone(),
        });
    }
    within_limits(&mut plan, &mut notes);
    let applied = check_plan(state, &package, &plan, &mut notes).await?;
    notes.sort_by_key(|note| std::cmp::Reverse(note.level));
    Ok((
        package,
        Analysis {
            format: Some(format),
            candidates,
            plan,
            notes,
            applied,
        },
    ))
}

/// Brings the plan's limits within the ones a problem may have, noting each
/// it changes: a package's limits are its judge's, and a limit beyond this
/// server's is the nearest one it allows.
fn within_limits(plan: &mut PackagePlan, notes: &mut Vec<PackageNoteView>) {
    let mut bound = |value: &mut Option<i32>,
                     range: std::ops::RangeInclusive<i32>,
                     (raised, lowered): (&str, &str),
                     unit: &str| {
        let Some(limit) = *value else { return };
        let within = limit.clamp(*range.start(), *range.end());
        if within != limit {
            let code = if within > limit { raised } else { lowered };
            *value = Some(within);
            notes.push(with(
                with(
                    host_note(
                        PackageNoteLevel::Warning,
                        code,
                        format!("The package's limit of {limit} {unit} becomes {within} {unit}, the nearest this server allows"),
                    ),
                    "limit",
                    limit,
                ),
                "allowed",
                within,
            ));
        }
    };
    bound(
        &mut plan.time_limit_ms,
        crate::models::problem::TIME_LIMIT_MS,
        ("timeLimitRaised", "timeLimitLowered"),
        "ms",
    );
    bound(
        &mut plan.memory_limit_kb,
        crate::models::problem::MEMORY_LIMIT_KB,
        ("memoryLimitRaised", "memoryLimitLowered"),
        "KiB",
    );
}

/// Checks `plan` against the package and the plugins this server serves,
/// noting what keeps it from importing and what it would lack. Answers,
/// for each config of the plan, whether the import writes it.
async fn check_plan(
    state: &AppState,
    package: &Package,
    plan: &PackagePlan,
    notes: &mut Vec<PackageNoteView>,
) -> Result<Vec<bool>, AppError> {
    let mut missing = BTreeSet::new();
    let mut need = |path: &str| {
        if !package.has(path) {
            missing.insert(path.to_string());
        }
    };
    for test in &plan.tests {
        need(&test.input);
        if let Some(output) = &test.output {
            need(output);
        }
    }
    for file in plan.checker_source.iter().chain(&plan.attachments) {
        need(&file.path);
    }
    for file in &plan.additional_files {
        need(&file.path);
    }
    for config in &plan.configs {
        visit_package_files(&config.config, &mut |path| need(path));
    }
    for path in missing {
        notes.push(with(
            host_note(
                PackageNoteLevel::Error,
                "missingFile",
                format!("The package holds no '{path}', which the format reads it from"),
            ),
            "path",
            path,
        ));
    }

    if plan.tests.is_empty() {
        notes.push(host_note(
            PackageNoteLevel::Warning,
            "noTests",
            "The package holds no test cases".into(),
        ));
    }
    let mut labels = HashSet::new();
    for test in &plan.tests {
        let label = test.label.trim();
        if label.is_empty() || label.chars().count() > 64 {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Error,
                    "badLabel",
                    format!("Test label '{label}' must be 1 to 64 characters"),
                ),
                "label",
                label,
            ));
        } else if !labels.insert(label) {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Error,
                    "duplicateLabel",
                    format!("Two tests are labelled '{label}'"),
                ),
                "label",
                label,
            ));
        }
    }
    let scores = crate::models::problem::TEST_CASE_SCORE;
    for test in plan.tests.iter().filter(|t| !scores.contains(&t.score)) {
        let note = host_note(
            PackageNoteLevel::Error,
            "badScore",
            format!(
                "Test '{}' is worth {} points; a test may be worth {} to {}",
                test.label,
                test.score,
                scores.start(),
                scores.end()
            ),
        );
        notes.push(with(
            with(with(note, "label", &test.label), "score", test.score),
            "max",
            scores.end(),
        ));
    }
    // Any statement may be the one imported, each with its title.
    let titles: BTreeSet<&str> = if plan.statements.is_empty() {
        BTreeSet::from([title_of(plan, None)])
    } else {
        plan.statements
            .iter()
            .map(|s| title_of(plan, Some(s)))
            .collect()
    };
    for title in titles {
        if crate::models::shared::validate_title(title).is_err() {
            let note = host_note(
                PackageNoteLevel::Error,
                "badTitle",
                format!(
                    "The title '{title}' must be 1 to {} characters",
                    crate::models::shared::TITLE_MAX_CHARS
                ),
            );
            notes.push(with(
                with(note, "title", title),
                "max",
                crate::models::shared::TITLE_MAX_CHARS,
            ));
        }
    }
    for file in plan.attachments.iter().chain(&plan.checker_source) {
        if validate_flat_filename(&file.filename).is_err() {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Error,
                    "badFilename",
                    format!("'{}' is not a valid file name", file.filename),
                ),
                "filename",
                &file.filename,
            ));
        }
    }
    for file in &plan.additional_files {
        if validate_virtual_path(&file.filename).is_err() {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Error,
                    "badFilename",
                    format!("'{}' is not a valid file name", file.filename),
                ),
                "filename",
                &file.filename,
            ));
        }
    }

    for statement in &plan.statements {
        if statement.content.len() > crate::models::problem::MAX_CONTENT_BYTES {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Error,
                    "statementTooLarge",
                    format!("The '{}' statement is larger than 1 MB", statement.language),
                ),
                "language",
                &statement.language,
            ));
        }
    }
    // Two files under one name would be refused by the database once the
    // problem's rows are written: the preview says so first.
    let mut names = BTreeSet::new();
    let mut duplicate = |scope: &str, filename: &str, notes: &mut Vec<PackageNoteView>| {
        if !names.insert((scope.to_string(), filename.to_string())) {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Error,
                    "duplicateFilename",
                    format!("Two files are named '{filename}'"),
                ),
                "filename",
                filename,
            ));
        }
    };
    for file in &plan.attachments {
        duplicate("attachment", &file.filename, notes);
    }
    for file in &plan.checker_source {
        duplicate("checker", &file.filename, notes);
    }
    for file in &plan.additional_files {
        let path = validate_virtual_path(&file.filename).unwrap_or_else(|_| file.filename.clone());
        duplicate(&format!("additional:{}", file.language), &path, notes);
    }
    let mut languages = BTreeSet::new();
    for file in &plan.additional_files {
        if crate::handlers::additional_file::validate_language_code(&file.language).is_err()
            && languages.insert(file.language.clone())
        {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Error,
                    "badLanguage",
                    format!("'{}' is not a language code", file.language),
                ),
                "language",
                &file.language,
            ));
        }
    }
    // The texts the import reads whole: a checker's source and the files a
    // setting takes as text.
    let mut texts: BTreeSet<&str> = plan
        .checker_source
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    for config in &plan.configs {
        visit_texts(&config.config, &mut |path| {
            texts.insert(path);
        });
    }
    for path in texts {
        if package.size(path).is_some_and(|size| size > MAX_TEXT_BYTES) {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Error,
                    "fileTooLarge",
                    format!("'{path}' is larger than the 4 MB a text the import reads may be"),
                ),
                "path",
                path,
            ));
        }
    }

    if let Some(problem_type) = &plan.problem_type
        && !state
            .known_keys(Provided::ProblemType)
            .await
            .contains(problem_type)
    {
        notes.push(with(
            host_note(
                PackageNoteLevel::Error,
                "unknownProblemType",
                format!("No plugin provides the problem type '{problem_type}' this package needs"),
            ),
            "key",
            problem_type,
        ));
    }
    if let Some(format) = &plan.checker_format {
        if !state
            .known_keys(Provided::CheckerFormat)
            .await
            .contains(format)
        {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Error,
                    "unknownCheckerFormat",
                    format!("No plugin provides the checker format '{format}' this package needs"),
                ),
                "key",
                format,
            ));
        } else if !plan.checker_source.is_empty()
            && state.plugin_lifecycle.checker_source_of(format).is_none()
        {
            notes.push(with(
                host_note(
                    PackageNoteLevel::Warning,
                    "checkerSourceUnused",
                    format!("The '{format}' checker compiles no source, so the package's checker source is left out"),
                ),
                "key",
                format,
            ));
        }
    }

    let registry = state.plugins.get_registry();
    let schemas = SchemaSource::of(state);
    let mut applied = Vec::with_capacity(plan.configs.len());
    for config in &plan.configs {
        let declared = schemas.served_here(&config.plugin).is_ok()
            && crate::services::plugin_config::declared(
                registry,
                &config.plugin,
                &config.namespace,
            )
            .is_some_and(|ns| ns.scopes.contains(&ConfigScope::Problem));
        if !declared {
            notes.push(with(
                with(
                    host_note(
                        PackageNoteLevel::Warning,
                        "configNotApplied",
                        format!(
                            "No plugin this server serves takes {}'s '{}' settings on a problem, so they are left out",
                            config.plugin, config.namespace
                        ),
                    ),
                    "plugin",
                    &config.plugin,
                ),
                "namespace",
                &config.namespace,
            ));
            applied.push(false);
            continue;
        }
        // The schema's verdict on the settings as the import would write
        // them; the plugin's own check needs the problem's test data
        // ([`try_import`]).
        let mut value = config.config.clone();
        substitute_package_files(&mut value, &mut |kind, _| {
            Ok(match kind {
                FileUse::Text => serde_json::Value::String(String::new()),
                FileUse::Blob => serde_json::Value::String("0".repeat(64)),
            })
        })?;
        if let Err(AppError::InvalidConfig(errors)) = check_schema(
            registry,
            ConfigScope::Problem,
            &config.plugin,
            &config.namespace,
            &value,
        ) {
            for error in errors {
                notes.push(config_note(
                    PackageNoteLevel::Error,
                    &config.plugin,
                    &config.namespace,
                    &error,
                ));
            }
        }
        applied.push(true);
    }
    Ok(applied)
}

/// What a plugin finds wrong with the settings a package gives a problem: an
/// error keeps it from importing, a warning is for the setter to fix after.
fn config_note(
    level: PackageNoteLevel,
    plugin: &str,
    namespace: &str,
    error: &FieldError,
) -> PackageNoteView {
    let (code, verb) = if level == PackageNoteLevel::Error {
        ("configRefused", "are refused")
    } else {
        ("configIssue", "need fixing once imported")
    };
    let note = host_note(
        level,
        code,
        format!(
            "{plugin}'s '{namespace}' settings {verb}, at {}: {}",
            error.path, error.message
        ),
    );
    [
        ("plugin", plugin),
        ("namespace", namespace),
        ("path", &error.path),
        ("message", &error.message),
    ]
    .into_iter()
    .fold(note, |note, (name, value)| with(note, name, value))
}

/// Tries the import `analysis` stands for, as far as its plugins judge it:
/// the problem, its tests without their bodies and its configs are written
/// as [`import`] writes them, in a transaction that is rolled back, and what
/// the plugins refuse or find missing is noted. So a package the preview
/// calls importable is one the import takes. Nothing is stored: a config
/// that names a stored file is tried with a placeholder for its hash.
async fn try_import(
    state: &AppState,
    package: Package,
    analysis: &mut Analysis,
) -> Result<(), AppError> {
    if !analysis.importable() {
        return Ok(());
    }
    let plan = &analysis.plan;
    let configs = applied_configs(plan, &analysis.applied);
    let mut paths: BTreeSet<String> = BTreeSet::new();
    for config in &configs {
        visit_texts(&config.config, &mut |path| {
            paths.insert(path.to_string());
        });
    }
    paths.extend(plan.checker_source.iter().map(|f| f.path.clone()));
    let (package, texts) = blocking(package, move |package| {
        paths
            .into_iter()
            .map(|path| {
                let text = package.text(&path, MAX_TEXT_BYTES)?;
                Ok((path, text))
            })
            .collect::<Result<BTreeMap<_, _>, AppError>>()
    })
    .await?;
    let text_of = |path: &str| texts.get(path).cloned().unwrap_or_default();

    let mut writes = Vec::with_capacity(configs.len() + 1);
    for config in configs {
        let mut value = config.config;
        substitute_package_files(&mut value, &mut |kind, path| {
            Ok(serde_json::Value::String(match kind {
                FileUse::Text => text_of(path),
                FileUse::Blob => "0".repeat(64),
            }))
        })?;
        writes.push((config.plugin, config.namespace, value));
    }
    let checker_format = plan.checker_format.clone().unwrap_or_default();
    let checker = plan
        .checker_source
        .iter()
        .map(|f| checker_file(&f.filename, text_of(&f.path)))
        .collect();
    writes.extend(checker_write(state, &checker_format, checker));
    if writes.is_empty() {
        return Ok(());
    }

    let now = state.clock.now();
    let txn = sea_orm::TransactionTrait::begin(&state.db).await?;
    let model = problem::ActiveModel {
        // Below every id a problem gets, so a preview uses none of those up.
        id: Set(-rand::random_range(1..=i32::MAX)),
        title: Set(plan.title.clone()),
        content: Set(String::new()),
        time_limit: Set(plan.time_limit_ms.unwrap_or(DEFAULT_TIME_LIMIT_MS)),
        memory_limit: Set(plan.memory_limit_kb.unwrap_or(DEFAULT_MEMORY_LIMIT_KB)),
        problem_type: Set(plan.problem_type.clone().unwrap_or_default()),
        checker_format: Set(checker_format),
        default_contest_type: Set(String::new()),
        show_test_details: Set(false),
        is_public: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&txn)
    .await?;
    let edit = TestDataEdit::of_new_problem(txn, model.clone());
    for (position, test) in plan.tests.iter().enumerate() {
        let body = |path: Option<&str>| PreparedTestCaseBody {
            inline_text: String::new(),
            blob_hash: None,
            size: path.and_then(|p| package.size(p)).unwrap_or(0) as i64,
            preview: String::new(),
        };
        let input = body(Some(&test.input));
        let output = body(test.output.as_deref());
        planned_test(model.id, position, test, input, output, now)?
            .insert(edit.db())
            .await?;
    }
    let mut found = Vec::new();
    for (plugin_id, namespace, value) in writes {
        match write_problem_config(state, &edit, model.id, &plugin_id, &namespace, value).await {
            Ok(()) => {}
            Err(AppError::InvalidConfig(errors)) => {
                found.extend(errors.iter().map(|error| {
                    config_note(PackageNoteLevel::Error, &plugin_id, &namespace, error)
                }));
            }
            Err(other) => return Err(other),
        }
    }
    let outcome = issues_of(
        edit.db(),
        &ConfigChecker::of(state),
        Subject::flag_of(model.id),
        Reads::Through(edit.txn()),
    )
    .await?;
    for issue in outcome.issues.iter().filter_map(ConfigIssue::of_stored) {
        found.extend(issue.errors.iter().map(|error| {
            config_note(
                PackageNoteLevel::Warning,
                &issue.plugin_id,
                &issue.namespace,
                error,
            )
        }));
    }
    drop(edit);
    analysis.notes.extend(found);
    analysis
        .notes
        .sort_by_key(|note| std::cmp::Reverse(note.level));
    Ok(())
}

/// The configs of `plan` an import writes.
fn applied_configs(plan: &PackagePlan, applied: &[bool]) -> Vec<PackageConfig> {
    plan.configs
        .iter()
        .zip(applied)
        .filter(|(_, applied)| **applied)
        .map(|(config, _)| config.clone())
        .collect()
}

/// A checker source file as its plugin's config holds it.
fn checker_file(filename: &str, content: String) -> serde_json::Value {
    serde_json::json!({ "filename": filename, "content": content })
}

/// The config that stores a checker's source `files`, when there are any and
/// a plugin compiles them for `checker_format`.
fn checker_write(
    state: &AppState,
    checker_format: &str,
    files: Vec<serde_json::Value>,
) -> Option<(String, String, serde_json::Value)> {
    if files.is_empty() {
        return None;
    }
    let (plugin_id, namespace) = state.plugin_lifecycle.checker_source_of(checker_format)?;
    Some((plugin_id, namespace, serde_json::json!({ "files": files })))
}

/// The row of a plan's `test`, the `position`th.
fn planned_test(
    problem_id: i32,
    position: usize,
    test: &PackageTest,
    input: PreparedTestCaseBody,
    output: PreparedTestCaseBody,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<crate::entity::test_case::ActiveModel, AppError> {
    let position = i32::try_from(position)
        .map_err(|_| AppError::Validation("The package holds too many tests".into()))?;
    let label = test.label.trim().to_string();
    let mut row = new_test_case(problem_id, position, label, input, output, now);
    row.score = Set(test.score);
    row.is_sample = Set(test.sample);
    Ok(row)
}

/// Writes one config of the problem `edit` creates, checked as every config
/// write is.
async fn write_problem_config(
    state: &AppState,
    edit: &TestDataEdit,
    problem_id: i32,
    plugin_id: &str,
    namespace: &str,
    value: serde_json::Value,
) -> Result<(), AppError> {
    let (_, change) = write_config(
        edit.db(),
        state.plugins.as_ref(),
        SchemaSource::of(state),
        Reads::Through(edit.txn()),
        &ConfigTarget::problem(problem_id),
        plugin_id,
        namespace,
        value,
        RowSettings::KEPT,
    )
    .await?;
    // The import's recheck of the whole problem covers every config of it.
    drop(change);
    Ok(())
}

/// How a config value uses a package file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileUse {
    /// `{"$package_text": path}`: its text.
    Text,
    /// `{"$package_blob": path}`: its content hash once stored.
    Blob,
}

/// The package file an object in a config value stands for, if it is one.
fn package_file(value: &serde_json::Value) -> Option<(FileUse, &str)> {
    let object = value.as_object()?;
    if object.len() != 1 {
        return None;
    }
    let (key, path) = object.iter().next()?;
    let kind = match key.as_str() {
        PACKAGE_TEXT => FileUse::Text,
        PACKAGE_BLOB => FileUse::Blob,
        _ => return None,
    };
    Some((kind, path.as_str()?))
}

/// Calls `visit` with each package file a config value takes as text.
fn visit_texts<'a>(value: &'a serde_json::Value, visit: &mut impl FnMut(&'a str)) {
    if let Some((kind, path)) = package_file(value) {
        if kind == FileUse::Text {
            visit(path);
        }
        return;
    }
    match value {
        serde_json::Value::Array(items) => items.iter().for_each(|v| visit_texts(v, visit)),
        serde_json::Value::Object(map) => map.values().for_each(|v| visit_texts(v, visit)),
        _ => {}
    }
}

fn visit_package_files(value: &serde_json::Value, visit: &mut impl FnMut(&str)) {
    if let Some((_, path)) = package_file(value) {
        visit(path);
        return;
    }
    match value {
        serde_json::Value::Array(items) => items.iter().for_each(|v| visit_package_files(v, visit)),
        serde_json::Value::Object(map) => map.values().for_each(|v| visit_package_files(v, visit)),
        _ => {}
    }
}

/// Replaces every package file object in `value` with what `resolve` makes
/// of it.
fn substitute_package_files(
    value: &mut serde_json::Value,
    resolve: &mut impl FnMut(FileUse, &str) -> Result<serde_json::Value, AppError>,
) -> Result<(), AppError> {
    if let Some((kind, path)) = package_file(value) {
        let path = path.to_string();
        *value = resolve(kind, &path)?;
        return Ok(());
    }
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                substitute_package_files(item, resolve)?;
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values_mut() {
                substitute_package_files(item, resolve)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The preview of `analysis` of the package staged as `hash`.
pub(crate) fn preview(name: String, analysis: &Analysis) -> PackagePreview {
    let plan = &analysis.plan;
    let mut groups: Vec<PackageTestGroupView> = Vec::new();
    for test in &plan.tests {
        let group = match groups.iter_mut().find(|g| g.name == test.group) {
            Some(group) => group,
            None => {
                groups.push(PackageTestGroupView {
                    name: test.group.clone(),
                    tests: 0,
                    samples: 0,
                    score: 0,
                });
                groups.last_mut().expect("just pushed")
            }
        };
        group.tests += 1;
        group.samples += usize::from(test.sample);
        group.score += i64::from(test.score);
    }
    PackagePreview {
        package: name,
        format: analysis.format.as_ref().map(Format::as_ref),
        candidates: analysis.candidates.iter().map(Format::as_ref).collect(),
        title: plan.title.clone(),
        statements: plan
            .statements
            .iter()
            .map(|s| PackageStatementView {
                language: s.language.clone(),
                title: s.title.clone(),
                content: s.content.clone(),
            })
            .collect(),
        time_limit_ms: plan.time_limit_ms,
        memory_limit_kb: plan.memory_limit_kb,
        problem_type: plan.problem_type.clone(),
        checker_format: plan.checker_format.clone(),
        checker_files: plan
            .checker_source
            .iter()
            .map(|f| f.filename.clone())
            .collect(),
        test_count: plan.tests.len(),
        sample_count: plan.tests.iter().filter(|t| t.sample).count(),
        test_groups: groups,
        attachments: plan
            .attachments
            .iter()
            .map(|f| f.filename.clone())
            .collect(),
        additional_files: plan
            .additional_files
            .iter()
            .map(|f| PackageAdditionalFileView {
                language: f.language.clone(),
                filename: f.filename.clone(),
            })
            .collect(),
        configs: plan
            .configs
            .iter()
            .zip(&analysis.applied)
            .map(|(c, applied)| PackageConfigView {
                plugin_id: c.plugin.clone(),
                namespace: c.namespace.clone(),
                applied: *applied,
            })
            .collect(),
        notes: analysis.notes.clone(),
        importable: analysis.importable(),
    }
}

/// The statement to import: the one in `language`, else the first.
fn statement<'a>(plan: &'a PackagePlan, language: Option<&str>) -> Option<&'a PackageStatement> {
    language
        .and_then(|language| plan.statements.iter().find(|s| s.language == language))
        .or_else(|| plan.statements.first())
}

/// The title a problem imported with `statement` takes: the statement's own,
/// else the package's.
fn title_of<'a>(plan: &'a PackagePlan, statement: Option<&'a PackageStatement>) -> &'a str {
    statement
        .map(|s| s.title.trim())
        .filter(|t| !t.is_empty())
        .unwrap_or(plan.title.trim())
}

/// What an import sets that the package may not say.
pub(crate) struct ImportChoices {
    pub(crate) statement_language: Option<String>,
    pub(crate) problem_type: Option<String>,
    pub(crate) default_contest_type: String,
}

/// The stored path an attachment's URL names, as the problem page links it
/// (`scopeAttachmentUrl` in the web app).
/// `content` with each link to package file `path` (`package:<path>`)
/// pointing at `url`. A link ends where a Markdown or HTML link does, so a
/// link to `a.png` leaves one to `a.png.bak` alone.
fn replace_package_link(content: &str, path: &str, url: &str) -> String {
    let link = format!("{PACKAGE_LINK_SCHEME}{path}");
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(at) = rest.find(&link) {
        let after = &rest[at + link.len()..];
        let ends = after
            .chars()
            .next()
            .is_none_or(|c| c == ')' || c == '"' || c == '\'' || c == '>' || c.is_whitespace());
        out.push_str(&rest[..at]);
        out.push_str(if ends { url } else { &link });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn attachment_url(problem_id: i32, attachment: Uuid) -> String {
    use crate::routes::{API_PATH, V1_PATH};
    format!("{API_PATH}{V1_PATH}/problems/{problem_id}/attachments/{attachment}")
}

/// Imports `package`, read as `analysis`, as a new problem. Refuses a
/// package whose analysis has errors.
pub(crate) async fn import(
    state: &AppState,
    package: Package,
    analysis: Analysis,
    choices: ImportChoices,
    progress: &Progress,
) -> Result<problem::Model, AppError> {
    if !analysis.importable() {
        let errors: Vec<String> = analysis
            .notes
            .iter()
            .filter(|n| n.level == PackageNoteLevel::Error)
            .map(|n| n.message.clone())
            .collect();
        return Err(AppError::Validation(if errors.is_empty() {
            "No package format this server reads recognizes this archive".into()
        } else {
            format!("The package cannot be imported: {}", errors.join("; "))
        }));
    }
    let plan = analysis.plan;
    let chosen = statement(&plan, choices.statement_language.as_deref());
    let title = title_of(&plan, chosen).to_string();
    // A problem holds a statement; a package without one starts with its
    // title, for the setter to write the rest in the editor.
    let content = chosen
        .map(|s| s.content.clone())
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| format!("# {title}"));
    let problem_type = plan
        .problem_type
        .clone()
        .or(choices.problem_type)
        .ok_or_else(|| {
            AppError::Validation("problem_type is required: the package names none".into())
        })?;

    let mut new_problem = crate::handlers::problem::new_problem(
        state,
        broccoli_api_types::problem::CreateProblemRequest {
            title,
            content,
            time_limit: plan.time_limit_ms.unwrap_or(DEFAULT_TIME_LIMIT_MS),
            memory_limit: plan.memory_limit_kb.unwrap_or(DEFAULT_MEMORY_LIMIT_KB),
            problem_type,
            checker_format: plan.checker_format.clone(),
            default_contest_type: choices.default_contest_type,
            show_test_details: None,
            is_public: None,
            submission_format: None,
        },
    )
    .await?;
    let checker_format = match &new_problem.checker_format {
        Set(format) => format.clone(),
        _ => {
            return Err(AppError::Internal(
                "a new problem has no checker format".into(),
            ));
        }
    };

    // Everything the problem holds, unpacked and stored before the
    // transaction opens, so it holds its locks only while it writes rows.
    let tests = plan.tests.clone();
    let attachments = plan.attachments.clone();
    let additional = plan.additional_files.clone();
    let checker_files = plan.checker_source.clone();
    let configs = applied_configs(&plan, &analysis.applied);
    progress.set_total(tests.len() as u64);
    let unpacking = progress.clone();
    let (mut package, unpacked) = blocking(package, move |package| {
        let mut bodies = Vec::with_capacity(tests.len());
        for test in &tests {
            unpacking.advance();
            let input = package.extract(&test.input)?;
            let output = match &test.output {
                Some(path) => package.extract(path)?,
                None => TestCaseFile {
                    file: tempfile::NamedTempFile::new().map_err(|e| {
                        AppError::Internal(format!("Failed to create a temporary file: {e}"))
                    })?,
                    size: 0,
                },
            };
            bodies.push((input, output));
        }
        let mut files = Vec::new();
        for path in attachments
            .iter()
            .map(|f| &f.path)
            .chain(additional.iter().map(|f| &f.path))
        {
            files.push(package.extract(path)?);
        }
        let mut checker = Vec::new();
        for file in &checker_files {
            let content = package.text(&file.path, MAX_TEXT_BYTES)?;
            checker.push(checker_file(&file.filename, content));
        }
        Ok((bodies, files, checker))
    })
    .await?;
    let (bodies, files, checker) = unpacked;
    let mut prepared = Vec::with_capacity(bodies.len());
    for (input, output) in bodies {
        prepared.push((
            StoredBody::store(input, &*state.blob_store).await?,
            StoredBody::store(output, &*state.blob_store).await?,
        ));
    }
    let mut stored_files = Vec::with_capacity(files.len());
    for file in files {
        let size = i64::try_from(file.size)
            .map_err(|_| AppError::Validation("A package file is too large".into()))?;
        stored_files.push((state.blob_store.put_stream(reopen(&file)?).await?, size));
    }
    // The configs with their package files in place: each file a config
    // names, as text and stored as a blob, whichever the config uses.
    let mut written_configs = Vec::with_capacity(configs.len());
    for config in configs {
        let mut value = config.config.clone();
        let mut uses = Vec::new();
        visit_package_files(&value, &mut |path| uses.push(path.to_string()));
        let (back, read) = blocking(package, move |package| {
            let mut read = Vec::with_capacity(uses.len());
            for path in uses {
                let text = package.text(&path, MAX_TEXT_BYTES)?;
                let file = package.extract(&path)?;
                read.push((path, text, file));
            }
            Ok(read)
        })
        .await?;
        package = back;
        let mut contents = BTreeMap::new();
        for (path, text, file) in read {
            let blob = state.blob_store.put_stream(reopen(&file)?).await?;
            contents.insert(path, (text, blob));
        }
        substitute_package_files(&mut value, &mut |kind, path| {
            let (text, blob) = contents
                .get(path)
                .ok_or_else(|| AppError::Internal(format!("package file '{path}' not read")))?;
            Ok(serde_json::Value::String(match kind {
                FileUse::Text => text.clone(),
                FileUse::Blob => blob.to_hex(),
            }))
        })?;
        written_configs.push((config.plugin, config.namespace, value));
    }
    drop(package);

    let now = state.clock.now();
    new_problem.created_at = Set(now);
    new_problem.updated_at = Set(now);
    let txn = sea_orm::TransactionTrait::begin(&state.db).await?;
    let model = new_problem.insert(&txn).await?;
    let edit = TestDataEdit::of_new_problem(txn, model.clone());
    let db = edit.db();

    for (position, (test, (input, output))) in plan.tests.iter().zip(prepared).enumerate() {
        let (input, output) = (input.prepared().await?, output.prepared().await?);
        planned_test(model.id, position, test, input, output, now)?
            .insert(db)
            .await?;
    }

    let mut stored = stored_files.into_iter();
    let mut content = model.content.clone();
    for file in &plan.attachments {
        let (hash, size) = stored.next().expect("one stored file per attachment");
        let id = Uuid::now_v7();
        problem_attachment::ActiveModel {
            id: Set(id),
            problem_id: Set(model.id),
            path: Set(file.filename.clone()),
            content_hash: Set(hash.to_hex()),
            filename: Set(file.filename.clone()),
            content_type: Set(mime_guess::from_path(&file.filename)
                .first()
                .map(|m| m.to_string())),
            size: Set(size),
            created_at: Set(now),
        }
        .insert(db)
        .await?;
        content = replace_package_link(&content, &file.path, &attachment_url(model.id, id));
    }
    for file in &plan.additional_files {
        let (hash, size) = stored.next().expect("one stored file per additional file");
        crate::handlers::additional_file::validate_language_code(&file.language)?;
        let path =
            validate_virtual_path(&file.filename).map_err(|e| AppError::Validation(e.into()))?;
        let filename = path.rsplit('/').next().unwrap_or(&path).to_string();
        additional_file::ActiveModel {
            id: Set(Uuid::now_v7()),
            problem_id: Set(model.id),
            language: Set(file.language.clone()),
            path: Set(path),
            content_hash: Set(hash.to_hex()),
            content_type: Set(mime_guess::from_path(&filename)
                .first()
                .map(|m| m.to_string())),
            filename: Set(filename),
            size: Set(size),
            created_at: Set(now),
        }
        .insert(db)
        .await?;
    }
    let model = if content != model.content {
        let mut active: problem::ActiveModel = model.into();
        active.content = Set(content);
        active.update(db).await?
    } else {
        model
    };

    let mut writes = written_configs;
    writes.extend(checker_write(state, &checker_format, checker));
    for (plugin_id, namespace, value) in writes {
        write_problem_config(state, &edit, model.id, &plugin_id, &namespace, value).await?;
    }
    // What a plugin finds missing but does not refuse is in the preview's
    // warnings and the problem's config issues, for the setter to fix.
    edit.commit(state, OnConfigBreak::Allow).await?;
    ConfigChange::of_problem(model.id)
        .recheck(&state.db, &ConfigChecker::of(state), Reads::Committed)
        .await;
    Ok(model)
}

/// A reader of an unpacked file from its start.
fn reopen(file: &TestCaseFile) -> Result<BoxReader, AppError> {
    let file = file
        .file
        .reopen()
        .map_err(|e| AppError::Internal(format!("Failed to reopen a temporary file: {e}")))?;
    Ok(Box::new(tokio::fs::File::from_std(file)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_in_one_folder_is_rooted_inside_it() {
        assert_eq!(
            single_root(["pkg/problem.xml", "pkg/tests/01"].into_iter()),
            Some("pkg".into())
        );
        assert_eq!(single_root(["problem.xml", "tests/01"].into_iter()), None);
        assert_eq!(single_root(["a/x", "b/y"].into_iter()), None);
        assert_eq!(single_root(["x"].into_iter()), None);
    }

    #[test]
    fn package_files_in_a_config_are_found_and_replaced() {
        let mut value = serde_json::json!({
            "sources": [{"filename": "m.cpp", "hash": {"$package_blob": "files/m.cpp"}}],
            "text": {"$package_text": "files/t.txt"},
            "plain": {"$package_text": "x", "other": 1},
        });
        let mut seen = Vec::new();
        visit_package_files(&value, &mut |path| seen.push(path.to_string()));
        seen.sort();
        assert_eq!(seen, ["files/m.cpp", "files/t.txt"]);
        substitute_package_files(&mut value, &mut |kind, path| {
            Ok(serde_json::Value::String(format!("{kind:?}:{path}")))
        })
        .unwrap();
        assert_eq!(value["sources"][0]["hash"], "Blob:files/m.cpp");
        assert_eq!(value["text"], "Text:files/t.txt");
        assert_eq!(value["plain"]["other"], 1);
    }
}

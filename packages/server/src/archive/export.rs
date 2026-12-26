//! Writing an archive: every record of the contests, read in one snapshot of
//! the database, and the blobs they name, streamed into a [`Sink`]. See the
//! module docs of [`crate::archive`] for the layout.
//!
//! The snapshot is held only while rows are read. Blobs (tests, attachments,
//! config files) are content addressed and never change, so they are copied
//! after it commits, as are the plugins' records, which plugins read
//! themselves: a long export never holds back the database's cleanup.
//!
//! Each table is read through one statement whose rows stream from the
//! database as they are written, so an export of a contest of any size holds
//! one record in memory at a time. Records go out as JSON built by the
//! database (`to_jsonb`), so a column a later migration adds is archived
//! without a change here.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Seek, Write};

use anyhow::Context;
use common::storage::{ContentHash, StorageError};
use futures::TryStreamExt;
use sea_orm::sqlx::{self, AssertSqlSafe, Postgres, Row, Transaction};
use serde_json::{Map, Value, json};

use super::job::Progress;
use super::plugins::{self, Outcome};
use super::sink::{Finished, Sink};
use super::{FORMAT, named, safe_path, slug};
use crate::bundle::{Schemas, content_hashes, plugin_schemas, withhold_config};
use crate::host_funcs::config::{extract_plugin_id, strip_namespace_prefix};
use crate::models::archive::{ArchiveWarning as Warning, ArchiveWarningCode as Code};
use crate::models::submission::SubmissionFile;
use crate::state::AppState;

/// A finished export.
pub struct Exported {
    pub archive: Finished,
    pub file_name: String,
    /// What the archive lacks.
    pub warnings: Vec<Warning>,
}

/// One contest of the archive.
struct Contest {
    id: i32,
    title: String,
    row: Value,
    /// `contests/<id>-<title>/`.
    dir: String,
}

/// One problem of the archive.
struct Problem {
    id: i32,
    title: String,
    /// `problems/<id>-<title>/`.
    dir: String,
}

/// A blob a problem names, copied once the snapshot has committed.
struct PendingBlob {
    /// The archive path to write it at.
    path: String,
    hash: String,
    size: Option<u64>,
    /// Where `problem.json` names it (a JSON pointer), set to `null` when
    /// the blob is missing.
    pointer: String,
}

/// A problem read in the snapshot, waiting for its blobs.
struct PendingProblem {
    dir: String,
    record: Map<String, Value>,
    blobs: Vec<PendingBlob>,
    config_blobs: BTreeSet<String>,
}

/// What the export gathers for the manifest as it goes.
#[derive(Default)]
struct Notes {
    warnings: Vec<Warning>,
    withheld: Vec<Value>,
    configs_left_out: BTreeSet<String>,
    plugins: Vec<Outcome>,
}

/// The ids as a SQL list of integer literals.
fn id_list(ids: &[i32]) -> String {
    if ids.is_empty() {
        return "NULL".into();
    }
    ids.iter()
        .map(i32::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Export `contest_ids` as archive `archive_id`, for the account
/// `requested_by`.
pub async fn export(
    state: &AppState,
    archive_id: i32,
    contest_ids: &[i32],
    requested_by: Option<i32>,
    includes_activity: bool,
    progress: &Progress,
) -> anyhow::Result<Exported> {
    anyhow::ensure!(!contest_ids.is_empty(), "the archive names no contest");
    let now = state.clock.now();
    let mut conn = state.db.acquire().await?;
    let mut tx = sqlx::Connection::begin(conn.raw()).await?;
    // One snapshot for every table, however long the export runs.
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL statement_timeout = 0")
        .execute(&mut *tx)
        .await?;

    let contests = contests(&mut tx, contest_ids).await?;
    // The contests' problems, and any problem submitted to that has since
    // left its contest.
    let problem_ids: Vec<i32> = sqlx::query_scalar(
        "SELECT problem_id FROM contest_problem WHERE contest_id = ANY($1) \
         UNION SELECT problem_id FROM submission WHERE contest_id = ANY($1) ORDER BY 1",
    )
    .bind(contest_ids)
    .fetch_all(&mut *tx)
    .await?;
    let problems = problems(&mut tx, &problem_ids).await?;
    let total: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM submission WHERE contest_id = ANY($1)) \
              + (SELECT count(*) FROM test_case_result r JOIN submission s \
                   ON s.id = r.submission_id WHERE s.contest_id = ANY($1)) \
              + (SELECT count(*) FROM code_run WHERE contest_id = ANY($1)) \
              + (SELECT count(*) FROM clarification WHERE contest_id = ANY($1)) \
              + (SELECT count(*) FROM test_case WHERE problem_id = ANY($2))",
    )
    .bind(contest_ids)
    .bind(&problem_ids)
    .fetch_one(&mut *tx)
    .await?;
    progress.set_total(total.max(0) as u64);

    let config_rows = format!(
        "(scope = 'problem' AND ref_id IN (SELECT id::text FROM problem WHERE id IN ({p}))) \
         OR (scope = 'contest' AND ref_id IN (SELECT id::text FROM contest WHERE id IN ({c}))) \
         OR (scope = 'contest_problem' AND split_part(ref_id, ':', 1) IN \
             (SELECT id::text FROM contest WHERE id IN ({c})))",
        p = id_list(&problem_ids),
        c = id_list(contest_ids),
    );
    let schemas = plugin_schemas(
        &mut tx,
        &*state.blob_store,
        &state.config.plugin.plugins_dir,
        &config_rows,
    )
    .await?;
    let requested_by_name: Option<String> = match requested_by {
        Some(id) => {
            sqlx::query_scalar("SELECT username FROM \"user\" WHERE id = $1")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?
        }
        None => None,
    };

    let mut sink = Sink::create(now)?;
    let mut notes = Notes::default();
    sink.file(
        "README.txt",
        readme(&contests, includes_activity).into_bytes(),
    )
    .await?;
    let problem_dirs: HashMap<i32, String> =
        problems.iter().map(|p| (p.id, p.dir.clone())).collect();
    let mut pending = Vec::with_capacity(problems.len());
    for problem in &problems {
        pending
            .push(read_problem(&mut tx, &mut sink, &schemas, &mut notes, problem, progress).await?);
    }
    let mut contest_blobs = Vec::new();
    for contest in &contests {
        contest_blobs.extend(
            write_contest(
                &mut tx,
                &mut sink,
                &schemas,
                &mut notes,
                contest,
                &problem_dirs,
                includes_activity,
                progress,
            )
            .await?,
        );
    }
    tx.commit().await?;
    drop(conn);

    for problem in pending {
        write_problem(state, &mut sink, &mut notes, problem, progress).await?;
    }
    // A contest attachment missing from storage stays listed in
    // `contest.json` (written above) and is noted as a warning.
    for pending in contest_blobs {
        progress.check()?;
        blob(
            state,
            &mut sink,
            &mut notes,
            &pending.path,
            &pending.hash,
            pending.size,
        )
        .await?;
    }
    let (archivers, unserved) = plugins::archivers(state)?;
    for plugin in unserved {
        notes
            .warnings
            .push(Warning::new(Code::PluginNotServed, &[("plugin", &plugin)]));
    }
    for contest in &contests {
        for archiver in &archivers {
            progress.check()?;
            let folder = format!("{}plugins/{}/", contest.dir, archiver.plugin_id);
            let outcome =
                plugins::archive_contest(state, &mut sink, archiver, contest.id, &folder).await?;
            if let Some(error) = &outcome.error {
                notes.warnings.push(Warning::new(
                    Code::PluginFailed,
                    &[("plugin", &outcome.plugin), ("contest", &contest.title)],
                ));
                tracing::warn!(
                    plugin = %outcome.plugin,
                    contest = contest.id,
                    error,
                    "A plugin's records were left out of a contest archive"
                );
            }
            notes.plugins.push(outcome);
        }
    }

    if !notes.configs_left_out.is_empty() {
        let namespaces = notes
            .configs_left_out
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        notes.warnings.push(Warning::new(
            Code::ConfigsLeftOut,
            &[("namespaces", &namespaces)],
        ));
    }
    let mut manifest = Map::new();
    manifest.insert("format".into(), FORMAT.into());
    manifest.insert("archive_id".into(), archive_id.into());
    manifest.insert("generated_at".into(), json!(now));
    manifest.insert("server_version".into(), env!("CARGO_PKG_VERSION").into());
    manifest.insert("requested_by".into(), json!(requested_by_name));
    manifest.insert("includes_activity".into(), includes_activity.into());
    manifest.insert(
        "contests".into(),
        contests
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "title": c.title,
                    "folder": c.dir,
                    "start_time": c.row.get("start_time"),
                    "end_time": c.row.get("end_time"),
                    "ends_at": c.row.get("ends_at"),
                })
            })
            .collect(),
    );
    manifest.insert(
        "problems".into(),
        problems
            .iter()
            .map(|p| json!({ "id": p.id, "title": p.title, "folder": p.dir }))
            .collect(),
    );
    manifest.insert("plugins".into(), serde_json::to_value(&notes.plugins)?);
    manifest.insert("withheld_secrets".into(), Value::Array(notes.withheld));
    manifest.insert("warnings".into(), json!(notes.warnings));
    let archive = sink.finish(manifest).await?;
    Ok(Exported {
        archive,
        file_name: file_name(&contests, now),
        warnings: notes.warnings,
    })
}

async fn contests(tx: &mut Transaction<'_, Postgres>, ids: &[i32]) -> anyhow::Result<Vec<Contest>> {
    let rows: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!(
        // `ends_at`: when it ends, its scheduled end moved by every pause
        // (one still going counted until the snapshot).
        "SELECT (to_jsonb(c) || jsonb_build_object('ends_at', {}))::text \
             FROM contest c WHERE id = ANY($1) ORDER BY array_position($1, c.id)",
        crate::utils::contest::end_sql("c", "now()")
    )))
    .bind(ids)
    .fetch_all(&mut **tx)
    .await?;
    let mut contests = Vec::new();
    for row in rows {
        let row: Value = serde_json::from_str(&row)?;
        let id = row["id"].as_i64().context("a contest row has no id")? as i32;
        let title = row["title"].as_str().unwrap_or_default().to_string();
        contests.push(Contest {
            dir: format!("contests/{}/", named(id, &title)),
            id,
            title,
            row,
        });
    }
    let found: HashSet<i32> = contests.iter().map(|c| c.id).collect();
    let missing: Vec<String> = ids
        .iter()
        .filter(|id| !found.contains(id))
        .map(i32::to_string)
        .collect();
    anyhow::ensure!(
        missing.is_empty(),
        "the contests {} no longer exist",
        missing.join(", ")
    );
    Ok(contests)
}

async fn problems(tx: &mut Transaction<'_, Postgres>, ids: &[i32]) -> anyhow::Result<Vec<Problem>> {
    let rows = sqlx::query("SELECT id, title FROM problem WHERE id = ANY($1) ORDER BY id")
        .bind(ids)
        .fetch_all(&mut **tx)
        .await?;
    rows.iter()
        .map(|row| {
            let id: i32 = row.try_get("id")?;
            let title: String = row.try_get("title")?;
            Ok(Problem {
                dir: format!("problems/{}/", named(id, &title)),
                id,
                title,
            })
        })
        .collect()
}

fn file_name(contests: &[Contest], now: chrono::DateTime<chrono::Utc>) -> String {
    let date = now.format("%Y-%m-%d");
    match contests {
        [one] => match slug(&one.title) {
            s if s.is_empty() => format!("contest-{}-{date}.zip", one.id),
            s => format!("{s}-{date}.zip"),
        },
        many => format!("{}-contests-{date}.zip", many.len()),
    }
}

/// The part of `README.txt` that is the same in every archive.
const README_LAYOUT: &str = r#"
contests/<contest>/
  contest.json            settings, plugins on or off, configs and problems
  participants.csv        the roster
  problems.csv            label, title and folder of each problem
  submissions.csv         every submission, as last judged
  clarifications.jsonl    questions and announcements, with replies
  pauses.jsonl            each pause: when, who paused and resumed, why
  participant_pauses.jsonl, time_adjustments.jsonl
                          each contestant's own pauses and extra time
  disqualifications.jsonl each disqualification and reinstatement
  data/*.jsonl            full records: participants, submissions,
                          judgements (rejudges), test results, custom runs,
                          submission feedback, clarification templates
  sources/<user>/<id>-<problem>/   each submission's files
  plugins/<plugin>/       what each plugin keeps, when it keeps anything
  attachments/            files attached to the contest as a whole
problems/<problem>/
  problem.json, statement.md, tests/, checker/, attachments/,
  additional-files/, config-files/
manifest.json             every file's size and SHA-256
SHA256SUMS                check with: sha256sum -c SHA256SUMS

.jsonl files hold one JSON record per line. Times are UTC.
Passwords and secret plugin settings are not included.

contests/<比赛>/ 下是比赛设置、选手名单、提交记录（submissions.csv）、提问与公告、
完整评测数据（data/，含重测记录与每个测试点的结果）、选手源代码（sources/）、
暂停、加时与取消资格的记录、各插件保留的数据（plugins/）和比赛附件（attachments/）。
problems/<题目>/ 下是题面、测试数据、检查器和附件。manifest.json 与 SHA256SUMS 记录每个文件的 SHA-256，可用
sha256sum -c SHA256SUMS 校验。时间均为 UTC。归档不含密码和插件的密钥设置。
"#;

fn readme(contests: &[Contest], includes_activity: bool) -> String {
    let mut text = String::from(
        "Broccoli contest archive / Broccoli 比赛归档\n\
         ==========================================\n\n",
    );
    for contest in contests {
        text.push_str(&format!(
            "{}  {} ({} - {})\n",
            contest.dir,
            contest.title,
            contest.row["start_time"].as_str().unwrap_or("?"),
            contest.row["ends_at"].as_str().unwrap_or("?"),
        ));
    }
    text.push_str(README_LAYOUT);
    if includes_activity {
        text.push_str(README_ACTIVITY);
    }
    text
}

/// The part of `README.txt` an archive with sign-in activity adds.
const README_ACTIVITY: &str = r#"
This archive also holds sign-in activity, which is personal data:
contests/<contest>/activity/
  account_events.jsonl        sign-ins, failed sign-ins, sign-outs, ended
                              sessions and address changes of everyone who
                              took part, from an hour before the start to an
                              hour after the end, with address and browser
  submission_addresses.jsonl  the address and session of each submission

本归档还包含登录记录（个人信息）：contests/<比赛>/activity/ 下是参赛者在比赛开始前
一小时至结束后一小时内的登录、登录失败、退出、会话失效与地址变化（含 IP 和浏览器），
以及每次提交的 IP 与会话。
"#;

/// A file written in pieces into a temporary file, then copied into the
/// archive whole: for files written beside others (a contest's
/// submissions list beside its sources).
struct Spool {
    out: std::io::BufWriter<std::fs::File>,
}

impl Spool {
    fn new() -> anyhow::Result<Self> {
        Ok(Self {
            out: std::io::BufWriter::new(tempfile::tempfile()?),
        })
    }

    fn line(&mut self, line: &str) -> anyhow::Result<()> {
        self.out.write_all(line.as_bytes())?;
        self.out.write_all(b"\n")?;
        Ok(())
    }

    async fn copy_into(self, sink: &mut Sink, path: &str) -> anyhow::Result<()> {
        let mut file = self.out.into_inner().map_err(|e| e.into_error())?;
        let size = file.stream_position()?;
        file.rewind()?;
        sink.copy(path, Some(size), tokio::fs::File::from_std(file))
            .await?;
        Ok(())
    }
}

/// A CSV file: a UTF-8 byte-order mark so spreadsheets read it as UTF-8, and
/// RFC 4180 quoting.
struct Csv(Spool);

impl Csv {
    fn new(header: &[&str]) -> anyhow::Result<Self> {
        let mut spool = Spool::new()?;
        spool.out.write_all("\u{feff}".as_bytes())?;
        let mut csv = Self(spool);
        csv.row(header.iter().map(|h| h.to_string()))?;
        Ok(csv)
    }

    fn row(&mut self, fields: impl IntoIterator<Item = String>) -> anyhow::Result<()> {
        let line: Vec<String> = fields.into_iter().map(|f| csv_field(&f)).collect();
        self.0.out.write_all(line.join(",").as_bytes())?;
        self.0.out.write_all(b"\r\n")?;
        Ok(())
    }
}

/// One CSV field, quoted when it must be. Text a spreadsheet would run as a
/// formula (starting with `=`, `+`, `-`, `@`, a tab or a carriage return)
/// gets a leading `'`, since names and titles here are typed by users.
fn csv_field(text: &str) -> String {
    let text = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) && text.parse::<f64>().is_err()
    {
        format!("'{text}")
    } else {
        text.to_string()
    };
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

/// A JSON value as CSV text: a string as itself, `null` empty.
fn cell(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| cell(Some(v)))
            .collect::<Vec<_>>()
            .join(";"),
        Some(other) => other.to_string(),
    }
}

/// A name as one path segment.
fn segment(text: &str) -> String {
    safe_path(text).replace('/', "_")
}

/// Names handed out in one folder.
#[derive(Default)]
struct Names(HashSet<String>);

impl Names {
    /// `name`, or `name` with `~2`, `~3`, ... before its extension when the
    /// folder has it already. Names are compared ignoring case, since
    /// Windows and macOS unzip `Main.cpp` and `main.cpp` to one file.
    fn take(&mut self, name: String) -> String {
        if self.0.insert(name.to_lowercase()) {
            return name;
        }
        let (stem, ext) = match name.rfind('.') {
            Some(dot) if dot > 0 && !name[dot..].contains('/') => name.split_at(dot),
            _ => (name.as_str(), ""),
        };
        let mut n = 2;
        loop {
            let candidate = format!("{stem}~{n}{ext}");
            if self.0.insert(candidate.to_lowercase()) {
                return candidate;
            }
            n += 1;
        }
    }
}

/// Copy blob `hash` of `size` bytes into the archive at `path`. A blob
/// missing from storage is noted, not fatal: the rest of the archive is
/// still worth having.
async fn blob(
    state: &AppState,
    sink: &mut Sink,
    notes: &mut Notes,
    path: &str,
    hash: &str,
    size: Option<u64>,
) -> anyhow::Result<bool> {
    let parsed = match ContentHash::from_hex(hash) {
        Ok(parsed) => parsed,
        Err(_) => {
            notes
                .warnings
                .push(Warning::new(Code::BadHash, &[("path", path)]));
            return Ok(false);
        }
    };
    match state.blob_store.get_stream(&parsed).await {
        Ok(reader) => {
            sink.copy(path, size, reader).await?;
            Ok(true)
        }
        Err(StorageError::NotFound(_)) => {
            notes
                .warnings
                .push(Warning::new(Code::BlobMissing, &[("path", path)]));
            Ok(false)
        }
        Err(e) => Err(e).with_context(|| format!("read {path} from storage")),
    }
}

/// Which plugins one `scope` switches on or off at each of `ref_ids`, as
/// `(ref_id, plugin_id, enabled)`; a plugin with no record there is left
/// to the scope above.
async fn enablement(
    tx: &mut Transaction<'_, Postgres>,
    scope: &str,
    ref_ids: &[String],
) -> anyhow::Result<Vec<(String, String, bool)>> {
    let rows = sqlx::query(
        "SELECT ref_id, plugin_id, enabled FROM plugin_enablement \
         WHERE scope = $1 AND ref_id = ANY($2) ORDER BY ref_id, plugin_id",
    )
    .bind(scope)
    .bind(ref_ids)
    .fetch_all(&mut **tx)
    .await?;
    rows.iter()
        .map(|row| {
            Ok((
                row.try_get("ref_id")?,
                row.try_get("plugin_id")?,
                row.try_get("enabled")?,
            ))
        })
        .collect()
}

/// The configs of one `scope` and `ref_id` pattern, secrets withheld, by
/// namespace; and the blob hashes they name.
async fn configs(
    tx: &mut Transaction<'_, Postgres>,
    schemas: &Schemas,
    notes: &mut Notes,
    scope: &str,
    ref_ids: &[String],
) -> anyhow::Result<Vec<(String, String, Value)>> {
    let rows = sqlx::query(
        "SELECT ref_id, namespace, config::text AS config FROM plugin_config \
         WHERE scope = $1 AND ref_id = ANY($2) ORDER BY ref_id, namespace",
    )
    .bind(scope)
    .bind(ref_ids)
    .fetch_all(&mut **tx)
    .await?;
    let mut out = Vec::new();
    for row in rows {
        let ref_id: String = row.try_get("ref_id")?;
        let namespace: String = row.try_get("namespace")?;
        let text: String = row.try_get("config")?;
        let mut config: Value =
            serde_json::from_str(&text).context("a plugin_config row's config is not JSON")?;
        match withhold_config(schemas, &namespace, &mut config) {
            Ok(secrets) => {
                if !secrets.is_empty() {
                    notes.withheld.push(json!({
                        "scope": scope,
                        "ref_id": ref_id,
                        "namespace": namespace,
                        "secrets": secrets,
                    }));
                }
                out.push((ref_id, namespace, config));
            }
            Err(left) => {
                notes.configs_left_out.insert(left);
            }
        }
    }
    Ok(out)
}

/// Whether `namespace` (stored as `plugin:namespace`) holds checker source.
fn is_checker_source(schemas: &Schemas, namespace: &str) -> bool {
    schemas
        .get(extract_plugin_id(namespace))
        .and_then(Option::as_ref)
        .and_then(|namespaces| namespaces.get(strip_namespace_prefix(namespace)))
        .is_some_and(|ns| ns.checker_source)
}

/// Read problem `problem` in the snapshot: its statement, checker sources
/// and inline tests go to `sink` now, and the blobs it names wait in the
/// answer for [`write_problem`].
async fn read_problem(
    tx: &mut Transaction<'_, Postgres>,
    sink: &mut Sink,
    schemas: &Schemas,
    notes: &mut Notes,
    problem: &Problem,
    progress: &Progress,
) -> anyhow::Result<PendingProblem> {
    progress.check()?;
    let dir = &problem.dir;
    let mut blobs = Vec::new();
    let row: String =
        sqlx::query_scalar("SELECT row_to_json(p)::text FROM problem p WHERE id = $1")
            .bind(problem.id)
            .fetch_one(&mut **tx)
            .await?;
    let mut record: Map<String, Value> = serde_json::from_str(&row)?;
    let statement = match record.remove("content") {
        Some(Value::String(text)) => text,
        _ => String::new(),
    };
    sink.file(&format!("{dir}statement.md"), statement.into_bytes())
        .await?;

    // Configs, with checker sources as files.
    let mut config_map = Map::new();
    let mut config_blobs = BTreeSet::new();
    let mut checker = Vec::new();
    let mut checker_names = Names::default();
    for (_, namespace, config) in
        configs(tx, schemas, notes, "problem", &[problem.id.to_string()]).await?
    {
        config_blobs.extend(content_hashes(&config.to_string()));
        if is_checker_source(schemas, &namespace)
            && let Some(files) = config.get("files").and_then(Value::as_array)
        {
            for file in files {
                let (Some(name), Some(content)) = (
                    file.get("filename").and_then(Value::as_str),
                    file.get("content").and_then(Value::as_str),
                ) else {
                    continue;
                };
                let name = checker_names.take(segment(name));
                sink.file(&format!("{dir}checker/{name}"), content.as_bytes().to_vec())
                    .await?;
                checker.push(format!("checker/{name}"));
            }
        }
        config_map.insert(namespace, config);
    }

    // Tests, streamed: a problem's tests can be large.
    let mut tests = Vec::new();
    let mut test_names = Names::default();
    {
        let mut rows = sqlx::query(
            "SELECT label, position, score, is_sample, description, input, expected_output, \
                    input_blob_hash, expected_output_blob_hash, input_size, expected_output_size \
             FROM test_case WHERE problem_id = $1 ORDER BY position, id",
        )
        .bind(problem.id)
        .fetch(&mut **tx);
        let mut n = 0;
        while let Some(row) = rows.try_next().await? {
            let label: String = row.try_get("label")?;
            let stem = test_names.take(format!("{:03}-{}", n + 1, segment(&label)));
            let mut paths = Vec::new();
            for (ext, field, inline, hash, size) in [
                ("in", "input", "input", "input_blob_hash", "input_size"),
                (
                    "out",
                    "output",
                    "expected_output",
                    "expected_output_blob_hash",
                    "expected_output_size",
                ),
            ] {
                let file = format!("tests/{stem}.{ext}");
                let hash: Option<String> = row.try_get(hash)?;
                let size: Option<i64> = row.try_get(size)?;
                match hash {
                    Some(hash) => blobs.push(PendingBlob {
                        path: format!("{dir}{file}"),
                        hash,
                        size: size.map(|s| s.max(0) as u64),
                        pointer: format!("/tests/{n}/{field}"),
                    }),
                    None => {
                        let text: String = row.try_get(inline)?;
                        sink.file(&format!("{dir}{file}"), text.into_bytes())
                            .await?;
                    }
                }
                paths.push(file);
            }
            tests.push(json!({
                "label": label,
                "position": row.try_get::<i32, _>("position")?,
                "score": row.try_get::<i32, _>("score")?,
                "is_sample": row.try_get::<bool, _>("is_sample")?,
                "description": row.try_get::<Option<String>, _>("description")?,
                "input": paths[0],
                "output": paths[1],
            }));
            n += 1;
            progress.advance(1)?;
        }
    }

    // Attachments and additional files: one problem's, few.
    let mut attachments = Vec::new();
    let mut attachment_names = Names::default();
    let rows = sqlx::query(
        "SELECT path, filename, content_hash, content_type, size FROM problem_attachment \
         WHERE problem_id = $1 ORDER BY path",
    )
    .bind(problem.id)
    .fetch_all(&mut **tx)
    .await?;
    for (i, row) in rows.iter().enumerate() {
        let stored: String = row.try_get("path")?;
        let name = attachment_names.take(safe_path(&stored));
        let path = format!("attachments/{name}");
        let size: i64 = row.try_get("size")?;
        blobs.push(PendingBlob {
            path: format!("{dir}{path}"),
            hash: row.try_get("content_hash")?,
            size: Some(size.max(0) as u64),
            pointer: format!("/attachments/{i}/file"),
        });
        attachments.push(json!({
            "path": stored,
            "filename": row.try_get::<String, _>("filename")?,
            "content_type": row.try_get::<Option<String>, _>("content_type")?,
            "size": size,
            "file": path,
        }));
    }
    let mut additional = Vec::new();
    let mut additional_names = Names::default();
    let rows = sqlx::query(
        "SELECT language, path, filename, content_hash, size FROM additional_file \
         WHERE problem_id = $1 ORDER BY language, path",
    )
    .bind(problem.id)
    .fetch_all(&mut **tx)
    .await?;
    for (i, row) in rows.iter().enumerate() {
        let language: String = row.try_get("language")?;
        let stored: String = row.try_get("path")?;
        let name = additional_names.take(format!("{}/{}", segment(&language), safe_path(&stored)));
        let path = format!("additional-files/{name}");
        let size: i64 = row.try_get("size")?;
        blobs.push(PendingBlob {
            path: format!("{dir}{path}"),
            hash: row.try_get("content_hash")?,
            size: Some(size.max(0) as u64),
            pointer: format!("/additional_files/{i}/file"),
        });
        additional.push(json!({
            "language": language,
            "path": stored,
            "filename": row.try_get::<String, _>("filename")?,
            "size": size,
            "file": path,
        }));
    }

    let plugins: Map<String, Value> = enablement(tx, "problem", &[problem.id.to_string()])
        .await?
        .into_iter()
        .map(|(_, plugin, enabled)| (plugin, Value::Bool(enabled)))
        .collect();
    record.insert("statement".into(), "statement.md".into());
    record.insert("configs".into(), Value::Object(config_map));
    record.insert("plugins".into(), Value::Object(plugins));
    record.insert("checker".into(), json!(checker));
    record.insert("tests".into(), Value::Array(tests));
    record.insert("attachments".into(), Value::Array(attachments));
    record.insert("additional_files".into(), Value::Array(additional));
    Ok(PendingProblem {
        dir: dir.clone(),
        record,
        blobs,
        config_blobs,
    })
}

/// Copy a problem's blobs and write its `problem.json`, naming as missing
/// each blob storage no longer holds.
async fn write_problem(
    state: &AppState,
    sink: &mut Sink,
    notes: &mut Notes,
    problem: PendingProblem,
    progress: &Progress,
) -> anyhow::Result<()> {
    let PendingProblem {
        dir,
        mut record,
        blobs,
        config_blobs,
    } = problem;
    let mut root = Value::Object(std::mem::take(&mut record));
    for pending in blobs {
        progress.check()?;
        if !blob(
            state,
            sink,
            notes,
            &pending.path,
            &pending.hash,
            pending.size,
        )
        .await?
            && let Some(slot) = root.pointer_mut(&pending.pointer)
        {
            *slot = Value::Null;
        }
    }
    let mut config_files = Vec::new();
    for hash in config_blobs {
        let path = format!("config-files/{hash}");
        if let Ok(parsed) = ContentHash::from_hex(&hash)
            && state.blob_store.exists(&parsed).await.unwrap_or(false)
            && blob(state, sink, notes, &format!("{dir}{path}"), &hash, None).await?
        {
            config_files.push(path);
        }
    }
    if let Value::Object(map) = &mut root {
        map.insert("config_files".into(), json!(config_files));
    }
    sink.file(
        &format!("{dir}problem.json"),
        serde_json::to_vec_pretty(&root)?,
    )
    .await
}

/// Stream the rows of `sql` (one JSON text per row, bound to `contest`) into
/// `path` as JSON Lines, counting each row as progress when `counted`.
async fn jsonl(
    tx: &mut Transaction<'_, Postgres>,
    sink: &mut Sink,
    path: &str,
    sql: &str,
    contest: i32,
    progress: &Progress,
    counted: bool,
) -> anyhow::Result<u64> {
    const BATCH: usize = 64 * 1024;
    sink.begin(path, None).await?;
    let mut rows = sqlx::query_scalar::<_, String>(AssertSqlSafe(sql.to_string()))
        .bind(contest)
        .fetch(&mut **tx);
    let mut buffer = Vec::with_capacity(BATCH);
    let mut count = 0u64;
    let mut pending = 0u64;
    while let Some(line) = rows.try_next().await? {
        buffer.extend_from_slice(line.as_bytes());
        buffer.push(b'\n');
        count += 1;
        pending += 1;
        if buffer.len() >= BATCH {
            sink.write(std::mem::replace(&mut buffer, Vec::with_capacity(BATCH)))
                .await?;
            if counted {
                progress.advance(pending)?;
            } else {
                progress.check()?;
            }
            pending = 0;
        }
    }
    drop(rows);
    sink.write(buffer).await?;
    if counted {
        progress.advance(pending)?;
    }
    sink.end().await?;
    Ok(count)
}

#[allow(clippy::too_many_arguments)]
async fn write_contest(
    tx: &mut Transaction<'_, Postgres>,
    sink: &mut Sink,
    schemas: &Schemas,
    notes: &mut Notes,
    contest: &Contest,
    problem_dirs: &HashMap<i32, String>,
    includes_activity: bool,
    progress: &Progress,
) -> anyhow::Result<Vec<PendingBlob>> {
    progress.check()?;
    let dir = &contest.dir;
    let id = contest.id;

    // Attachments of the contest as a whole: listed here, their bytes
    // returned for the caller to copy once the snapshot is closed.
    let mut blobs = Vec::new();
    let mut attachments = Vec::new();
    let mut attachment_names = Names::default();
    let rows = sqlx::query(
        "SELECT path, filename, content_hash, content_type, size FROM contest_attachment \
         WHERE contest_id = $1 ORDER BY path",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await?;
    for (i, row) in rows.iter().enumerate() {
        let stored: String = row.try_get("path")?;
        let name = attachment_names.take(safe_path(&stored));
        let path = format!("attachments/{name}");
        let size: i64 = row.try_get("size")?;
        blobs.push(PendingBlob {
            path: format!("{dir}{path}"),
            hash: row.try_get("content_hash")?,
            size: Some(size.max(0) as u64),
            pointer: format!("/attachments/{i}/file"),
        });
        attachments.push(json!({
            "path": stored,
            "filename": row.try_get::<String, _>("filename")?,
            "content_type": row.try_get::<Option<String>, _>("content_type")?,
            "size": size,
            "file": path,
        }));
    }

    // Problems, by label.
    let rows = sqlx::query(
        "SELECT cp.problem_id, cp.label, cp.position, p.title, p.time_limit, p.memory_limit \
         FROM contest_problem cp JOIN problem p ON p.id = cp.problem_id \
         WHERE cp.contest_id = $1 ORDER BY cp.position, cp.label",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await?;
    let mut labels: HashMap<i32, String> = HashMap::new();
    let mut problem_list = Vec::new();
    let mut problems_csv = Csv::new(&[
        "label",
        "title",
        "problem_id",
        "folder",
        "time_limit_ms",
        "memory_limit_kb",
    ])?;
    for row in &rows {
        let problem_id: i32 = row.try_get("problem_id")?;
        let label: String = row.try_get("label")?;
        let title: String = row.try_get("title")?;
        let folder = problem_dirs.get(&problem_id).cloned().unwrap_or_default();
        let time_limit: i32 = row.try_get("time_limit")?;
        let memory_limit: i32 = row.try_get("memory_limit")?;
        problems_csv.row([
            label.clone(),
            title.clone(),
            problem_id.to_string(),
            folder.clone(),
            time_limit.to_string(),
            memory_limit.to_string(),
        ])?;
        problem_list.push(json!({
            "label": label,
            "position": row.try_get::<i32, _>("position")?,
            "problem_id": problem_id,
            "title": title,
            "folder": folder,
        }));
        labels.insert(problem_id, label);
    }
    problems_csv
        .0
        .copy_into(sink, &format!("{dir}problems.csv"))
        .await?;

    // The contest and its configs.
    let mut contest_configs = Map::new();
    for (_, namespace, config) in configs(tx, schemas, notes, "contest", &[id.to_string()]).await? {
        contest_configs.insert(namespace, config);
    }
    let problem_refs: Vec<String> = labels.keys().map(|p| format!("{id}:{p}")).collect();
    let mut problem_configs: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    for (ref_id, namespace, config) in
        configs(tx, schemas, notes, "contest_problem", &problem_refs).await?
    {
        let label = ref_id
            .split_once(':')
            .and_then(|(_, p)| p.parse::<i32>().ok())
            .and_then(|p| labels.get(&p).cloned())
            .unwrap_or(ref_id);
        problem_configs
            .entry(label)
            .or_default()
            .insert(namespace, config);
    }

    let contest_plugins: Map<String, Value> = enablement(tx, "contest", &[id.to_string()])
        .await?
        .into_iter()
        .map(|(_, plugin, enabled)| (plugin, Value::Bool(enabled)))
        .collect();
    let mut problem_plugins: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    for (ref_id, plugin, enabled) in enablement(tx, "contest_problem", &problem_refs).await? {
        let label = ref_id
            .split_once(':')
            .and_then(|(_, p)| p.parse::<i32>().ok())
            .and_then(|p| labels.get(&p).cloned())
            .unwrap_or(ref_id);
        problem_plugins
            .entry(label)
            .or_default()
            .insert(plugin, Value::Bool(enabled));
    }

    // The roster.
    let mut participants_csv = Csv::new(&[
        "user_id",
        "username",
        "display_name",
        "room",
        "seat",
        "machine",
        "members",
        "organization",
        "short_name",
        "pronunciation",
        "disqualified_at",
        "disqualified_reason",
        "registered_at",
        "roles",
        "account_deleted",
    ])?;
    let mut participants_jsonl = Spool::new()?;
    let mut participant_count = 0u64;
    {
        let mut rows = sqlx::query_scalar::<_, String>(
            "SELECT (to_jsonb(cu) || jsonb_build_object( \
                 'username', u.username, 'display_name', u.display_name, \
                 'account_deleted', u.deleted_at IS NOT NULL, \
                 'roles', coalesce((SELECT jsonb_agg(ur.role ORDER BY ur.role) \
                                    FROM user_role ur WHERE ur.user_id = u.id), '[]'::jsonb)))::text \
             FROM contest_user cu JOIN \"user\" u ON u.id = cu.user_id \
             WHERE cu.contest_id = $1 ORDER BY u.username",
        )
        .bind(id)
        .fetch(&mut **tx);
        while let Some(line) = rows.try_next().await? {
            let record: Value = serde_json::from_str(&line)?;
            participants_csv.row([
                cell(record.get("user_id")),
                cell(record.get("username")),
                cell(record.get("display_name")),
                cell(record.get("room")),
                cell(record.get("seat")),
                cell(record.get("machine")),
                cell(record.get("members")),
                cell(record.get("organization")),
                cell(record.get("short_name")),
                cell(record.get("pronunciation")),
                cell(record.get("disqualified_at")),
                cell(record.get("disqualified_reason")),
                cell(record.get("registered_at")),
                cell(record.get("roles")),
                cell(record.get("account_deleted")),
            ])?;
            participants_jsonl.line(&line)?;
            participant_count += 1;
        }
    }
    participants_csv
        .0
        .copy_into(sink, &format!("{dir}participants.csv"))
        .await?;
    participants_jsonl
        .copy_into(sink, &format!("{dir}data/participants.jsonl"))
        .await?;

    // Submissions: sources as files, beside a list and the full records.
    let mut submissions_csv = Csv::new(&[
        "id",
        "submitted_at",
        "username",
        "display_name",
        "problem",
        "language",
        "status",
        "verdict",
        "score",
        "time_ms",
        "memory_kb",
        "judged_at",
        "judgements",
        "sources",
    ])?;
    let mut submissions_jsonl = Spool::new()?;
    let mut submission_count = 0u64;
    {
        let mut rows = sqlx::query(
            "SELECT s.id, s.files::text AS files, \
                    ((to_jsonb(s) - 'files' - 'client_addr' - 'session_id') || jsonb_build_object( \
                        'username', u.username, 'display_name', u.display_name, \
                        'problem_label', cp.label, \
                        'judgements', (SELECT count(*) FROM submission_judgement j \
                                       WHERE j.submission_id = s.id)))::text AS record \
             FROM submission s \
             LEFT JOIN \"user\" u ON u.id = s.user_id \
             LEFT JOIN contest_problem cp \
               ON cp.contest_id = s.contest_id AND cp.problem_id = s.problem_id \
             WHERE s.contest_id = $1 ORDER BY s.id",
        )
        .bind(id)
        .fetch(&mut **tx);
        while let Some(row) = rows.try_next().await? {
            let submission: i32 = row.try_get("id")?;
            let files: String = row.try_get("files")?;
            let record: String = row.try_get("record")?;
            let mut record: Map<String, Value> = serde_json::from_str(&record)?;
            let files: Vec<SubmissionFile> = serde_json::from_str(&files)
                .with_context(|| format!("submission {submission}'s files"))?;
            let user = match record.get("username").and_then(Value::as_str) {
                Some(name) => segment(name),
                None => format!("user-{}", cell(record.get("user_id"))),
            };
            let label = record
                .get("problem_label")
                .and_then(Value::as_str)
                .map(segment)
                .unwrap_or_else(|| format!("problem-{}", cell(record.get("problem_id"))));
            let folder = format!("sources/{user}/{submission}-{label}/");
            let mut names = Names::default();
            let mut sources = Vec::new();
            for file in files {
                let name = names.take(safe_path(&file.filename));
                sink.file(&format!("{dir}{folder}{name}"), file.content.into_bytes())
                    .await?;
                sources.push(json!({
                    "filename": file.filename,
                    "file": format!("{folder}{name}"),
                }));
            }
            record.insert("files".into(), Value::Array(sources));
            let record = Value::Object(record);
            submissions_csv.row([
                cell(record.get("id")),
                cell(record.get("created_at")),
                cell(record.get("username")),
                cell(record.get("display_name")),
                cell(record.get("problem_label")),
                cell(record.get("language")),
                cell(record.get("status")),
                cell(record.get("verdict")),
                cell(record.get("score")),
                cell(record.get("time_used")),
                cell(record.get("memory_used")),
                cell(record.get("judged_at")),
                cell(record.get("judgements")),
                folder.clone(),
            ])?;
            submissions_jsonl.line(&record.to_string())?;
            submission_count += 1;
            progress.advance(1)?;
        }
    }
    submissions_csv
        .0
        .copy_into(sink, &format!("{dir}submissions.csv"))
        .await?;
    submissions_jsonl
        .copy_into(sink, &format!("{dir}data/submissions.jsonl"))
        .await?;

    let judgements = jsonl(
        tx,
        sink,
        &format!("{dir}data/judgements.jsonl"),
        "SELECT (to_jsonb(j) || jsonb_build_object( \
             'triggered_by_username', u.username))::text \
         FROM submission_judgement j JOIN submission s ON s.id = j.submission_id \
         LEFT JOIN \"user\" u ON u.id = j.triggered_by_user_id \
         WHERE s.contest_id = $1 ORDER BY j.submission_id, j.version, j.id",
        id,
        progress,
        false,
    )
    .await?;
    let test_results = jsonl(
        tx,
        sink,
        &format!("{dir}data/test_results.jsonl"),
        "SELECT (to_jsonb(r) || jsonb_build_object('test_label', t.label))::text \
         FROM test_case_result r JOIN submission s ON s.id = r.submission_id \
         LEFT JOIN test_case t ON t.id = r.test_case_id \
         WHERE s.contest_id = $1 ORDER BY r.submission_id, r.judgement_id, r.id",
        id,
        progress,
        true,
    )
    .await?;
    let clarifications = jsonl(
        tx,
        sink,
        &format!("{dir}clarifications.jsonl"),
        "SELECT (to_jsonb(c) || jsonb_build_object( \
             'author_username', a.username, \
             'recipient_username', r.username, \
             'resolved_by_username', rb.username, \
             'claimed_by_username', cb.username, \
             'replies', coalesce((SELECT jsonb_agg(to_jsonb(cr) || jsonb_build_object( \
                                      'author_username', ru.username) ORDER BY cr.id) \
                                  FROM clarification_reply cr \
                                  LEFT JOIN \"user\" ru ON ru.id = cr.author_id \
                                  WHERE cr.clarification_id = c.id), '[]'::jsonb)))::text \
         FROM clarification c \
         LEFT JOIN \"user\" a ON a.id = c.author_id \
         LEFT JOIN \"user\" r ON r.id = c.recipient_id \
         LEFT JOIN \"user\" rb ON rb.id = c.resolved_by \
         LEFT JOIN \"user\" cb ON cb.id = c.claimed_by \
         WHERE c.contest_id = $1 ORDER BY c.id",
        id,
        progress,
        true,
    )
    .await?;
    let clarification_templates = jsonl(
        tx,
        sink,
        &format!("{dir}data/clarification_templates.jsonl"),
        "SELECT (to_jsonb(t) || jsonb_build_object('created_by_username', u.username))::text \
         FROM clarification_template t LEFT JOIN \"user\" u ON u.id = t.created_by \
         WHERE t.contest_id = $1 ORDER BY t.id",
        id,
        progress,
        false,
    )
    .await?;
    let code_runs = jsonl(
        tx,
        sink,
        &format!("{dir}data/code_runs.jsonl"),
        "SELECT (to_jsonb(r) || jsonb_build_object( \
             'username', u.username, 'problem_label', cp.label))::text \
         FROM code_run r LEFT JOIN \"user\" u ON u.id = r.user_id \
         LEFT JOIN contest_problem cp ON cp.contest_id = r.contest_id AND cp.problem_id = r.problem_id \
         WHERE r.contest_id = $1 ORDER BY r.id",
        id,
        progress,
        true,
    )
    .await?;
    jsonl(
        tx,
        sink,
        &format!("{dir}data/code_run_results.jsonl"),
        "SELECT to_jsonb(x)::text FROM code_run_result x \
         JOIN code_run r ON r.id = x.code_run_id \
         WHERE r.contest_id = $1 ORDER BY x.code_run_id, x.id",
        id,
        progress,
        false,
    )
    .await?;

    let feedback = jsonl(
        tx,
        sink,
        &format!("{dir}data/submission_feedback.jsonl"),
        "SELECT (to_jsonb(f) || jsonb_build_object('username', u.username))::text \
         FROM submission_feedback f LEFT JOIN \"user\" u ON u.id = f.user_id \
         WHERE f.contest_id = $1 ORDER BY f.submission_id, f.plugin_id, f.state_key",
        id,
        progress,
        false,
    )
    .await?;

    let pauses = jsonl(
        tx,
        sink,
        &format!("{dir}pauses.jsonl"),
        "SELECT (to_jsonb(p) || jsonb_build_object( \
             'paused_by_username', pu.username, \
             'resumed_by_username', ru.username))::text \
         FROM contest_pause p \
         LEFT JOIN \"user\" pu ON pu.id = p.paused_by \
         LEFT JOIN \"user\" ru ON ru.id = p.resumed_by \
         WHERE p.contest_id = $1 ORDER BY p.started_at, p.id",
        id,
        progress,
        false,
    )
    .await?;

    let participant_pauses = jsonl(
        tx,
        sink,
        &format!("{dir}participant_pauses.jsonl"),
        "SELECT (to_jsonb(p) || jsonb_build_object( \
             'username', u.username, \
             'paused_by_username', pu.username, \
             'resumed_by_username', ru.username))::text \
         FROM contest_participant_pause p \
         LEFT JOIN \"user\" u ON u.id = p.user_id \
         LEFT JOIN \"user\" pu ON pu.id = p.paused_by \
         LEFT JOIN \"user\" ru ON ru.id = p.resumed_by \
         WHERE p.contest_id = $1 ORDER BY p.started_at, p.id",
        id,
        progress,
        false,
    )
    .await?;

    let time_adjustments = jsonl(
        tx,
        sink,
        &format!("{dir}time_adjustments.jsonl"),
        "SELECT (to_jsonb(a) || jsonb_build_object( \
             'username', u.username, 'actor_username', au.username))::text \
         FROM contest_time_adjustment a \
         LEFT JOIN \"user\" u ON u.id = a.user_id \
         LEFT JOIN \"user\" au ON au.id = a.actor_id \
         WHERE a.contest_id = $1 ORDER BY a.id",
        id,
        progress,
        false,
    )
    .await?;

    let disqualifications = jsonl(
        tx,
        sink,
        &format!("{dir}disqualifications.jsonl"),
        "SELECT (to_jsonb(d) || jsonb_build_object( \
             'username', u.username, 'actor_username', au.username))::text \
         FROM contest_disqualification d \
         LEFT JOIN \"user\" u ON u.id = d.user_id \
         LEFT JOIN \"user\" au ON au.id = d.actor_id \
         WHERE d.contest_id = $1 ORDER BY d.id",
        id,
        progress,
        false,
    )
    .await?;

    let activity = if includes_activity {
        Some(write_activity(tx, sink, dir, id, progress).await?)
    } else {
        None
    };

    let mut record = match &contest.row {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    record.insert("configs".into(), Value::Object(contest_configs));
    record.insert("problem_configs".into(), json!(problem_configs));
    record.insert("plugins".into(), Value::Object(contest_plugins));
    record.insert("problem_plugins".into(), json!(problem_plugins));
    record.insert("problems".into(), Value::Array(problem_list));
    record.insert("attachments".into(), Value::Array(attachments));
    record.insert(
        "counts".into(),
        json!({
            "participants": participant_count,
            "submissions": submission_count,
            "judgements": judgements,
            "test_results": test_results,
            "clarifications": clarifications,
            "clarification_templates": clarification_templates,
            "code_runs": code_runs,
            "submission_feedback": feedback,
            "pauses": pauses,
            "participant_pauses": participant_pauses,
            "time_adjustments": time_adjustments,
            "disqualifications": disqualifications,
        }),
    );
    if let Some((account_events, submission_addresses)) = activity {
        record.insert(
            "activity".into(),
            json!({
                "from": "an hour before the start",
                "to": "an hour after the end",
                "account_events": account_events,
                "submission_addresses": submission_addresses,
            }),
        );
    }
    sink.file(
        &format!("{dir}contest.json"),
        serde_json::to_vec_pretty(&record)?,
    )
    .await?;
    Ok(blobs)
}

/// The contest's sign-in activity under `activity/`: the account events of
/// everyone who took part (on the roster, or who submitted or asked), over
/// the span a staff review looks at, and each submission's address and
/// session, which `data/submissions.jsonl` leaves out. Returns how many
/// lines each file holds.
async fn write_activity(
    tx: &mut Transaction<'_, Postgres>,
    sink: &mut Sink,
    dir: &str,
    id: i32,
    progress: &Progress,
) -> anyhow::Result<(u64, u64)> {
    use crate::services::account_activity::WINDOW_MARGIN_MINUTES;
    let events_sql = format!(
        "WITH span AS ( \
             SELECT c.start_time - make_interval(mins => {WINDOW_MARGIN_MINUTES}) AS from_at, \
                    {closes} + make_interval(mins => {WINDOW_MARGIN_MINUTES}) AS to_at \
             FROM contest c WHERE c.id = $1), \
         took_part AS ( \
             SELECT user_id FROM contest_user WHERE contest_id = $1 \
             UNION SELECT user_id FROM submission WHERE contest_id = $1 \
             UNION SELECT author_id FROM clarification WHERE contest_id = $1) \
         SELECT (to_jsonb(e) || jsonb_build_object('username', u.username))::text \
         FROM account_event e \
         JOIN took_part t ON t.user_id = e.user_id \
         CROSS JOIN span \
         LEFT JOIN \"user\" u ON u.id = e.user_id \
         WHERE e.at >= span.from_at AND e.at <= span.to_at \
         ORDER BY e.at, e.id",
        closes = crate::utils::contest::closes_sql("c", "now()"),
    );
    let events = jsonl(
        tx,
        sink,
        &format!("{dir}activity/account_events.jsonl"),
        &events_sql,
        id,
        progress,
        false,
    )
    .await?;
    let addresses = jsonl(
        tx,
        sink,
        &format!("{dir}activity/submission_addresses.jsonl"),
        "SELECT jsonb_build_object( \
             'submission_id', s.id, 'user_id', s.user_id, 'username', u.username, \
             'created_at', s.created_at, 'session_id', s.session_id, \
             'client_addr', s.client_addr)::text \
         FROM submission s LEFT JOIN \"user\" u ON u.id = s.user_id \
         WHERE s.contest_id = $1 ORDER BY s.id",
        id,
        progress,
        false,
    )
    .await?;
    Ok((events, addresses))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_csv_field_is_quoted_when_it_must_be_and_never_runs_as_a_formula() {
        assert_eq!(csv_field("alice"), "alice");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(csv_field("@team"), "'@team");
        assert_eq!(csv_field("-5"), "-5");
        assert_eq!(csv_field("line\nbreak"), "\"line\nbreak\"");
    }

    #[test]
    fn a_name_taken_twice_in_a_folder_gets_a_number() {
        let mut names = Names::default();
        assert_eq!(names.take("main.cpp".into()), "main.cpp");
        assert_eq!(names.take("main.cpp".into()), "main~2.cpp");
        assert_eq!(names.take("main.cpp".into()), "main~3.cpp");
        assert_eq!(names.take("Makefile".into()), "Makefile");
        assert_eq!(names.take("Makefile".into()), "Makefile~2");
        assert_eq!(names.take(".hidden".into()), ".hidden");
        assert_eq!(names.take(".hidden".into()), ".hidden~2");
        assert_eq!(names.take("Main.CPP".into()), "Main~4.CPP");
    }
}

//! Contest archives: one or more contests, with everything they hold, as one
//! `.zip` an admin downloads and keeps, readable without Broccoli.
//!
//! An archive is a record, not a restore point: nothing reads one back into
//! a server. Moving problems, a contest and its roster between servers is
//! [`crate::bundle`]'s job, and a database dump with the blob storage is the
//! backup an installation restores from.
//!
//! The layout ([`FORMAT`]):
//!
//! ```text
//! README.txt
//! contests/<id>-<title>/
//!     contest.json              the contest's settings, configs and problems
//!     participants.csv          the roster, with each account's roles
//!     problems.csv              label, title and folder of each problem
//!     submissions.csv           one line per submission, as it was judged last
//!     clarifications.jsonl      questions and announcements, with their replies
//!     data/participants.jsonl   every participant's full record
//!     data/submissions.jsonl    every submission's full record
//!     data/judgements.jsonl     every judging of every submission (rejudges)
//!     data/test_results.jsonl   every test result of every judging
//!     data/code_runs.jsonl      custom runs, with their sources and inputs
//!     data/code_run_results.jsonl
//!     data/submission_feedback.jsonl  what plugins released on each submission
//!     sources/<user>/<submission id>-<label>/<file>
//!     plugins/<plugin id>/...   what each plugin keeps for the contest
//! problems/<id>-<title>/
//!     problem.json              settings, configs, tests, attachments
//!     statement.md
//!     tests/<n>-<label>.in, .out
//!     checker/<file>
//!     attachments/<path>
//!     additional-files/<language>/<path>
//!     config-files/<sha256>      blobs the problem's configs name
//! manifest.json                 format, contests, and every file's size and SHA-256
//! SHA256SUMS                    the same sums, for `sha256sum -c`
//! ```
//!
//! A plugin's records reach an archive only through `[server.archive]`
//! ([`plugins`]): the host names no plugin. A plugin whose records could not
//! be read is listed in the manifest's `plugins` and the job's warnings, and
//! the rest of the archive is written.
//!
//! Secret config fields are withheld as a [`crate::bundle`] withholds them,
//! and no account's password is carried.

pub mod export;
pub mod job;
pub mod plugins;
pub mod sink;
pub mod ticket;

/// The `format` of every archive this build writes.
pub const FORMAT: &str = "broccoli-archive/1";

pub(crate) const MANIFEST: &str = "manifest.json";
pub(crate) const SUMS: &str = "SHA256SUMS";

/// `text` as one path segment: letters and digits of any script kept, every
/// other run of characters a single `-`, trimmed, at most 48 characters.
/// Empty when nothing is left.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
            if out.chars().count() >= 48 {
                break;
            }
        } else {
            dash = true;
        }
    }
    out
}

/// A folder or file name for a record: `<id>-<slug of its name>`, or the id
/// alone when the name leaves nothing.
pub fn named(id: impl std::fmt::Display, name: &str) -> String {
    match slug(name) {
        s if s.is_empty() => id.to_string(),
        s => format!("{id}-{s}"),
    }
}

/// A file name a user or setter chose (a source file, an attachment's path)
/// as a path inside the archive: each `/`-separated segment kept when it is
/// a plain name, `_` where it is not (empty, `.`, `..`, or holding a
/// character no file system takes), so the path never leaves its folder.
pub fn safe_path(path: &str) -> String {
    let segments: Vec<String> = path
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .map(|segment| {
            let cleaned: String = segment
                .chars()
                .map(|c| {
                    if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            match cleaned.as_str() {
                "." | ".." => "_".to_string(),
                _ => cleaned.chars().take(120).collect(),
            }
        })
        .collect();
    if segments.is_empty() {
        "_".to_string()
    } else {
        segments.join("/")
    }
}

/// Every table of the schema, by what an archive does with it. A new table
/// is placed in one of these lists on purpose: the test
/// `every_table_is_archived_or_named_as_outside_a_contest` fails until it is.
pub const ARCHIVED_TABLES: &[&str] = &[
    "additional_file",
    "clarification",
    "clarification_reply",
    "clarification_template",
    "code_run",
    "code_run_result",
    "contest",
    "contest_attachment",
    "contest_disqualification",
    "contest_participant_pause",
    "contest_pause",
    "contest_problem",
    "contest_time_adjustment",
    "contest_user",
    "plugin_config",
    "plugin_enablement",
    "problem",
    "problem_attachment",
    "role",
    "submission",
    "submission_feedback",
    "submission_judgement",
    "test_case",
    "test_case_result",
    "user",
    "user_role",
];

/// Tables an archive leaves out, and why.
pub const NOT_ARCHIVED_TABLES: &[(&str, &str)] = &[
    (
        "account_event",
        "per-account login records with IPs, personal data kept 365 days; not contest data",
    ),
    (
        "alert_channel",
        "where staff alerts are pushed, with webhook secrets; server settings",
    ),
    (
        "alert_delivery",
        "what the alert channels were last told; operational",
    ),
    ("auth_session", "sign-in sessions"),
    (
        "broadcast_key",
        "credentials for a contest's broadcast overlays; hashes of secrets",
    ),
    (
        "contest_broadcast_asset",
        "a contest's broadcast artwork (backgrounds, logos); pictures for the show, not contest records",
    ),
    (
        "broadcast_issue",
        "what a contest's broadcast overlays reported going wrong; operational",
    ),
    (
        "broadcast_source",
        "what a contest's broadcast overlays last reported; operational",
    ),
    (
        "blob_data",
        "blob storage; the rows that name a blob carry it",
    ),
    (
        "client_issue",
        "browser errors per user with addresses; operational, not contest data",
    ),
    (
        "client_issue_screenshot",
        "pictures of a user's screen attached to their reports; operational, not contest data",
    ),
    ("contest_archive", "the archives themselves"),
    (
        "contest_problem_judge",
        "which judges answer which problem's questions; a staff arrangement",
    ),
    ("dead_letter_message", "the judging queue's failures"),
    ("device_authorization", "sign-in codes"),
    ("hook_event", "hook deliveries"),
    ("hook_event_delivery", "hook deliveries"),
    ("idempotency_key", "request replay"),
    ("import_job", "problem and test case imports in progress"),
    (
        "participant_batch",
        "staff's batch changes to a roster and how to undo them; the rows they changed are archived",
    ),
    (
        "judging_hold",
        "a live switch that pauses judging; nothing once the contest is over",
    ),
    ("platform_setting", "server settings"),
    ("plugin", "installed plugins"),
    (
        "plugin_group_role",
        "roles plugins grant from sign-in groups",
    ),
    ("plugin_login_secret", "plugin sign-in secrets"),
    ("plugin_replica", "where plugins are loaded"),
    (
        "plugin_storage",
        "plugin records; each plugin writes its own through [server.archive]",
    ),
    ("plugin_timer", "pending plugin callbacks"),
    ("refresh_tokens", "sign-in tokens"),
    ("role_permission", "server roles, not contest records"),
    ("seaql_migrations", "the schema's history"),
    (
        "seeded_role_permission",
        "server roles, not contest records",
    ),
    ("worker_sighting", "the judging machines seen lately"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_keeps_letters_of_every_script_and_joins_the_rest() {
        assert_eq!(slug("Day 1: Warm-up!"), "Day-1-Warm-up");
        assert_eq!(slug("  省选 第一轮  "), "省选-第一轮");
        assert_eq!(slug("../../etc"), "etc");
        assert_eq!(slug("!!!"), "");
        assert_eq!(slug(&"x".repeat(100)).len(), 48);
        assert_eq!(named(7, "!!!"), "7");
        assert_eq!(named(7, "A + B"), "7-A-B");
    }

    #[test]
    fn a_safe_path_never_leaves_its_folder() {
        assert_eq!(safe_path("main.cpp"), "main.cpp");
        assert_eq!(safe_path("src/Main.java"), "src/Main.java");
        assert_eq!(safe_path("../../etc/passwd"), "_/_/etc/passwd");
        assert_eq!(safe_path("/abs//x"), "abs/x");
        assert_eq!(safe_path("a\\..\\b"), "a/_/b");
        assert_eq!(safe_path("con:1?.txt"), "con_1_.txt");
        assert_eq!(safe_path(""), "_");
        assert_eq!(safe_path("题解.cpp"), "题解.cpp");
    }
}

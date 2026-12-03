//! The `[server.archive]` contract: how a plugin adds its records of a
//! contest to a contest archive.

use serde::{Deserialize, Serialize};

/// What the host passes a plugin's archive function: the contest, and the
/// `cursor` the plugin's previous answer for it returned (`None` on the first
/// call).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveContestInput {
    pub contest_id: i32,
    #[serde(default)]
    pub cursor: Option<String>,
}

/// A plugin's answer: files to write, and a `cursor` to be called with again
/// for more, or `None` once the plugin has written everything it keeps for
/// the contest. A plugin with nothing for the contest answers no files and no
/// cursor. Records that run long go in several calls, a page each, so no
/// answer holds more than [`ARCHIVE_ANSWER_MAX_BYTES`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveContestOutput {
    #[serde(default)]
    pub files: Vec<ArchiveFile>,
    #[serde(default)]
    pub cursor: Option<String>,
}

/// One file of an [`ArchiveContestOutput`]. `path` is relative to the
/// plugin's folder of the archive and passes [`check_archive_path`]; each
/// path is written once per contest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveFile {
    pub path: String,
    pub content: String,
}

/// The most bytes of file content one archive answer may carry.
pub const ARCHIVE_ANSWER_MAX_BYTES: usize = 16 * 1024 * 1024;

/// The most calls the host makes to one plugin for one contest.
pub const ARCHIVE_MAX_CALLS: u32 = 10_000;

/// Whether `path` may name a file in a plugin's archive folder: one to eight
/// `/`-separated segments of ASCII letters, digits, `.`, `-` and `_`, none
/// empty, none starting with `.`, at most 200 bytes in all.
pub fn check_archive_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > 200 {
        return Err(format!("archive path must be 1 to 200 bytes: '{path}'"));
    }
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() > 8 {
        return Err(format!("archive path has more than 8 segments: '{path}'"));
    }
    for segment in segments {
        let allowed = segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        if segment.is_empty() || segment.starts_with('.') || !allowed {
            return Err(format!(
                "archive path segment '{segment}' must be letters, digits, '.', '-' or '_', \
                 not empty and not starting with '.': '{path}'"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_paths_stay_inside_the_plugin_folder() {
        for ok in ["standings.json", "boards/final.csv", "a-b_c.d/e"] {
            assert!(check_archive_path(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "/abs",
            "a//b",
            "../up",
            "a/../b",
            ".hidden",
            "a/./b",
            "back\\slash",
            "spa ce",
            "名字.txt",
            "a/b/c/d/e/f/g/h/i",
        ] {
            assert!(check_archive_path(bad).is_err(), "{bad}");
        }
        assert!(check_archive_path(&"a".repeat(201)).is_err());
    }

    #[test]
    fn an_answer_without_fields_has_no_files_and_no_cursor() {
        let out: ArchiveContestOutput = serde_json::from_str("{}").unwrap();
        assert_eq!(out, ArchiveContestOutput::default());
    }
}

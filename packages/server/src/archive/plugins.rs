//! What plugins add to an archive: each plugin loaded here that declares
//! `[server.archive]` is called for each contest, page after page, and the
//! files it answers go under the contest's `plugins/<plugin id>/` folder.
//! The host knows nothing of what they hold.

use std::collections::HashSet;

use broccoli_server_sdk::types::{
    ARCHIVE_ANSWER_MAX_BYTES, ARCHIVE_MAX_CALLS, ArchiveContestInput, ArchiveContestOutput,
    check_archive_path,
};
use plugin_core::registry::PluginStatus;
use serde::Serialize;

use super::sink::Sink;
use crate::state::AppState;

/// A plugin that keeps records for archives, and its archive function.
#[derive(Debug, Clone)]
pub struct Archiver {
    pub plugin_id: String,
    pub function: String,
}

/// What one plugin wrote for one contest.
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub plugin: String,
    pub contest_id: i32,
    pub files: usize,
    /// Why the plugin's records are missing or incomplete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Every plugin loaded here that declares `[server.archive]`, by id.
pub fn archivers(state: &AppState) -> anyhow::Result<Vec<Archiver>> {
    let registry = state
        .plugins
        .get_registry()
        .read()
        .map_err(|_| anyhow::anyhow!("the plugin registry lock is poisoned"))?;
    let mut found: Vec<Archiver> = registry
        .values()
        .filter(|entry| entry.status == PluginStatus::Loaded)
        .filter_map(|entry| {
            let archive = entry.manifest.server.as_ref()?.archive.as_ref()?;
            Some(Archiver {
                plugin_id: entry.id.clone(),
                function: archive.function.clone(),
            })
        })
        .collect();
    found.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
    Ok(found)
}

/// Write `archiver`'s records of `contest_id` under `folder` (which ends in
/// `/`). A failure leaves what the plugin wrote before it, and says why.
pub async fn archive_contest(
    state: &AppState,
    sink: &mut Sink,
    archiver: &Archiver,
    contest_id: i32,
    folder: &str,
) -> anyhow::Result<Outcome> {
    let mut outcome = Outcome {
        plugin: archiver.plugin_id.clone(),
        contest_id,
        files: 0,
        error: None,
    };
    let mut written = HashSet::new();
    let mut cursor: Option<String> = None;
    for _ in 0..ARCHIVE_MAX_CALLS {
        let page = match call(state, archiver, contest_id, cursor.clone()).await {
            Ok(page) => page,
            Err(why) => {
                outcome.error = Some(why);
                return Ok(outcome);
            }
        };
        for file in page.files {
            if !written.insert(file.path.clone()) {
                outcome.error = Some(format!("answered {} twice", file.path));
                return Ok(outcome);
            }
            // The sink failing is the archive's failure, not the plugin's.
            sink.file(&format!("{folder}{}", file.path), file.content.into_bytes())
                .await?;
            outcome.files += 1;
        }
        match page.cursor {
            None => return Ok(outcome),
            Some(next) if Some(&next) == cursor.as_ref() => {
                outcome.error = Some("answered the cursor it was called with".into());
                return Ok(outcome);
            }
            Some(next) => cursor = Some(next),
        }
    }
    outcome.error = Some(format!("still had more after {ARCHIVE_MAX_CALLS} calls"));
    Ok(outcome)
}

/// One call, its answer checked.
async fn call(
    state: &AppState,
    archiver: &Archiver,
    contest_id: i32,
    cursor: Option<String>,
) -> Result<ArchiveContestOutput, String> {
    let input = serde_json::to_vec(&ArchiveContestInput { contest_id, cursor })
        .map_err(|e| e.to_string())?;
    let output = state
        .plugins
        .call_raw(
            &archiver.plugin_id,
            &archiver.function,
            input,
            state.plugins.get_config().background_call(),
        )
        .await
        .map_err(|e| {
            plugin_core::guest_log::about(
                &archiver.plugin_id,
                "A plugin's archive call failed",
                &format!("{} (contest {contest_id}): {e}", archiver.function),
            );
            format!("its archive call failed: {e}")
        })?;
    let page: ArchiveContestOutput = serde_json::from_slice(&output)
        .map_err(|e| format!("its archive answer is not one: {e}"))?;
    let bytes: usize = page.files.iter().map(|f| f.content.len()).sum();
    if bytes > ARCHIVE_ANSWER_MAX_BYTES {
        return Err(format!(
            "one archive answer held {bytes} bytes, over the {ARCHIVE_ANSWER_MAX_BYTES} an answer may"
        ));
    }
    for file in &page.files {
        check_archive_path(&file.path)?;
    }
    Ok(page)
}

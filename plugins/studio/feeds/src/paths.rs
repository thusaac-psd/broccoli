//! Where a subcommand keeps its state when not told: on Linux the system
//! directory its service uses, elsewhere the user's own data directory,
//! which survives a reboot and is the user's alone, unlike the temp dir.

use std::path::PathBuf;

/// The default directory named `name` for state off Linux: the user's
/// local data directory, else the temp dir on a system that has none.
pub fn user_state_dir(name: &str) -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("broccoli-feeds")
        .join(name)
}

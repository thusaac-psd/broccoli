//! The relay's side of recording: where MediaMTX writes, what the disk
//! holds, and turning recording on and off as studio answers.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The directory under the relay's own that holds every recording.
pub const RECORDINGS: &str = "recordings";

/// Where MediaMTX writes the segments of each feed, under `dir`.
pub fn record_path(dir: &Path) -> PathBuf {
    dir.join(RECORDINGS)
        .join("%path")
        .join("%Y-%m-%d_%H-%M-%S-%f")
}

/// Makes the recordings directory under `dir`, readable by this user
/// alone, as is one made before.
pub fn prepare(dir: &Path) -> std::io::Result<()> {
    let recordings = dir.join(RECORDINGS);
    std::fs::create_dir_all(&recordings)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&recordings, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// What studio answers about recording.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RecordAnswer {
    pub webcams: bool,
    pub screens: bool,
    pub delete_after_days: i32,
    /// For replays only: keep this many minutes instead of the days.
    #[serde(default)]
    pub delete_after_minutes: Option<i32>,
    #[serde(default)]
    pub delete: Option<String>,
    /// Seconds until the window closes: the relay stops recording then on
    /// its own if studio has not said so.
    pub stop_in_secs: u64,
}

/// The disk the recordings are on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct DiskReport {
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub recorded_bytes: u64,
}

impl DiskReport {
    /// The share of the disk free, in percent.
    pub fn free_percent(&self) -> f64 {
        if self.total_bytes == 0 {
            return 100.0;
        }
        self.free_bytes as f64 * 100.0 / self.total_bytes as f64
    }
}

/// Below this share free, the relay tells Operations.
pub const WARN_FREE_PERCENT: f64 = 5.0;

/// The free and total bytes of the filesystem holding `dir`.
#[cfg(unix)]
// `statvfs`'s counts are `u64` on 64-bit Linux and narrower elsewhere, such
// as macOS's 32-bit block counts.
#[allow(clippy::useless_conversion)]
pub fn space(dir: &Path) -> std::io::Result<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a NUL-terminated string and `stat` a zeroed
    // `statvfs` the call fills.
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let block = u64::from(stat.f_frsize);
    Ok((
        u64::from(stat.f_bavail) * block,
        u64::from(stat.f_blocks) * block,
    ))
}

/// The bytes the files under `dir` take; 0 for none.
pub fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => size_of(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// The disk under `dir`'s recordings: none where its space cannot be read.
pub fn disk(dir: &Path) -> Option<DiskReport> {
    let recordings = dir.join(RECORDINGS);
    #[cfg(unix)]
    {
        let (free_bytes, total_bytes) = space(dir).ok()?;
        Some(DiskReport {
            free_bytes,
            total_bytes,
            recorded_bytes: size_of(&recordings),
        })
    }
    #[cfg(not(unix))]
    {
        let _ = recordings;
        None
    }
}

/// Deletes every recording under `dir`, leaving the directory itself.
pub fn delete_all(dir: &Path) -> std::io::Result<()> {
    let recordings = dir.join(RECORDINGS);
    let entries = match std::fs::read_dir(&recordings) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// MediaMTX's API route that patches the path entry named `name`.
pub fn patch_route(name: &str) -> String {
    let mut encoded = String::with_capacity(name.len() * 3);
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("/v3/config/paths/patch/{encoded}")
}

/// The path entry studio's config gives contest `contest`'s feeds of
/// `kind`.
pub fn path_name(contest: i32, kind: &str) -> String {
    format!("~^c{contest}/u[1-9][0-9]*/{kind}$")
}

impl RecordAnswer {
    /// How long MediaMTX keeps a segment, in minutes: the answer's minutes
    /// for replays, else its days.
    pub fn keep_minutes(&self) -> i64 {
        match self.delete_after_minutes {
            Some(minutes) => i64::from(minutes.max(1)),
            None => i64::from(self.delete_after_days.max(1)) * 24 * 60,
        }
    }
}

/// The patch that sets one path entry's recording, keeping segments for
/// `keep_minutes`.
pub fn patch_body(record: bool, keep_minutes: i64) -> serde_json::Value {
    let keep = keep_minutes.max(1);
    let after = if keep % 60 == 0 {
        format!("{}h", keep / 60)
    } else {
        format!("{keep}m")
    };
    serde_json::json!({ "record": record, "recordDeleteAfter": after })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_entry_is_patched_by_its_encoded_name() {
        assert_eq!(path_name(7, "cam"), "~^c7/u[1-9][0-9]*/cam$");
        assert_eq!(
            patch_route(&path_name(7, "cam")),
            "/v3/config/paths/patch/~%5Ec7%2Fu%5B1-9%5D%5B0-9%5D%2A%2Fcam%24"
        );
        assert_eq!(
            patch_body(true, 30 * 24 * 60),
            serde_json::json!({ "record": true, "recordDeleteAfter": "720h" })
        );
        assert_eq!(
            patch_body(true, 10),
            serde_json::json!({ "record": true, "recordDeleteAfter": "10m" })
        );
    }

    #[test]
    fn replays_keep_minutes_and_a_relay_answer_without_them_keeps_days() {
        let answer: RecordAnswer = serde_json::from_value(serde_json::json!({
            "webcams": true, "screens": false, "delete_after_days": 1,
            "delete_after_minutes": 10, "stop_in_secs": 60
        }))
        .unwrap();
        assert_eq!(answer.keep_minutes(), 10);
        let days: RecordAnswer = serde_json::from_value(serde_json::json!({
            "webcams": true, "screens": true, "delete_after_days": 7, "stop_in_secs": 60
        }))
        .unwrap();
        assert_eq!(days.keep_minutes(), 7 * 24 * 60);
    }

    #[test]
    fn the_recordings_are_measured_and_deleted_leaving_the_directory() {
        let root = std::env::temp_dir().join(format!("broccoli-recordings-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let dir = Dir(root);
        assert_eq!(size_of(&dir.path().join(RECORDINGS)), 0);
        delete_all(dir.path()).unwrap();
        let feed = dir.path().join(RECORDINGS).join("c7/u3/cam");
        std::fs::create_dir_all(&feed).unwrap();
        std::fs::write(feed.join("a.mp4"), [0u8; 1000]).unwrap();
        std::fs::write(feed.join("b.mp4"), [0u8; 24]).unwrap();
        assert_eq!(size_of(&dir.path().join(RECORDINGS)), 1024);
        let report = disk(dir.path()).unwrap();
        assert_eq!(report.recorded_bytes, 1024);
        assert!(report.total_bytes >= report.free_bytes);
        delete_all(dir.path()).unwrap();
        assert!(dir.path().join(RECORDINGS).is_dir());
        assert_eq!(size_of(&dir.path().join(RECORDINGS)), 0);
    }

    /// A scratch directory, removed when dropped.
    struct Dir(PathBuf);

    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_recordings_are_readable_by_this_user_alone() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("broccoli-recordings-mode-{}", std::process::id()));
        let dir = Dir(root);
        let recordings = dir.path().join(RECORDINGS);
        std::fs::create_dir_all(&recordings).unwrap();
        std::fs::set_permissions(&recordings, std::fs::Permissions::from_mode(0o755)).unwrap();
        prepare(dir.path()).unwrap();
        let mode = std::fs::metadata(&recordings).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn the_free_share_is_a_percentage() {
        let disk = DiskReport {
            free_bytes: 50,
            total_bytes: 1000,
            recorded_bytes: 0,
        };
        assert_eq!(disk.free_percent(), 5.0);
        assert_eq!(DiskReport::default().free_percent(), 100.0);
    }
}

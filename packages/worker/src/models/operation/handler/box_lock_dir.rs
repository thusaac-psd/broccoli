//! Where a worker locks its isolate box ids, and the check that the place
//! reaches every worker on the host.
//!
//! isolate box `N` runs as the host uid `first_uid + N`. A container has its
//! own `/tmp` and `/run`, so neither this worker's lock files (see
//! [`super::box_id`]) nor isolate's own box locks reach a worker in another
//! container. Two worker containers that lock in private directories judge
//! in the same boxes under the same uid: the kernel counts a box's processes
//! per uid across the host, so a program's exec fails with EAGAIN while the
//! other container runs one in that box. A worker in a container with the
//! isolate sandbox therefore starts only when `box_id_lock_dir` is set and
//! has a mount of its own, which is what a host directory or named volume
//! shared by every worker container gives it. A worker outside a container
//! shares the host's temp dir with every other native worker, so the default
//! serves it.

use std::path::{Path, PathBuf};

/// What to do about it, in every refusal.
const REMEDY: &str = "isolate box N runs as host uid first_uid + N, so worker containers \
     that lock box ids in private directories judge in the same boxes. Mount one host \
     directory or named volume into every worker container on this host and set \
     BROCCOLI__WORKER__BOX_ID_LOCK_DIR to the path it is mounted at (the shipped compose \
     templates mount the `worker_box_ids` volume at /var/lib/broccoli/box-ids).";

/// Why a worker in a container refuses to lock box ids where it was told.
#[derive(Debug, thiserror::Error)]
pub enum BoxLockDirError {
    #[error(
        "this worker runs in a container with the isolate sandbox but [worker] box_id_lock_dir \
         is not set, so it would lock its box ids in its own private temp dir. {REMEDY}"
    )]
    Unset,
    #[error(
        "[worker] box_id_lock_dir {} is on this container's own filesystem, so no other worker \
         container on this host sees its locks. {REMEDY}",
        dir.display()
    )]
    ContainerPrivate { dir: PathBuf },
    #[error("[worker] box_id_lock_dir {}: {source}", dir.display())]
    Unusable {
        dir: PathBuf,
        source: std::io::Error,
    },
    #[error(
        "cannot read /proc/self/mountinfo to check that [worker] box_id_lock_dir {} is shared \
         with the other worker containers on this host: {source}",
        dir.display()
    )]
    Mounts {
        dir: PathBuf,
        source: std::io::Error,
    },
}

/// The directory a worker locks its box ids in: `setting`, or the process
/// temp dir when it is unset. With the isolate sandbox in a container,
/// `setting` must name a directory under a mount of its own (`mountinfo`
/// reads `/proc/self/mountinfo`).
pub fn box_lock_dir(
    setting: Option<&Path>,
    isolate: bool,
    in_container: bool,
    mountinfo: impl FnOnce() -> std::io::Result<String>,
) -> Result<PathBuf, BoxLockDirError> {
    if !(isolate && in_container) {
        return Ok(setting.map_or_else(
            || std::env::temp_dir().join("broccoli-box-ids"),
            Path::to_path_buf,
        ));
    }
    let dir = setting.ok_or(BoxLockDirError::Unset)?.to_path_buf();
    let unusable = |source| BoxLockDirError::Unusable {
        dir: dir.clone(),
        source,
    };
    std::fs::create_dir_all(&dir).map_err(unusable)?;
    let canonical = dir.canonicalize().map_err(unusable)?;
    let mounts = mountinfo().map_err(|source| BoxLockDirError::Mounts {
        dir: dir.clone(),
        source,
    })?;
    match mount_point_of(&canonical, &mounts) {
        Some(point) if point != Path::new("/") => Ok(dir),
        _ => Err(BoxLockDirError::ContainerPrivate { dir }),
    }
}

/// The mount point in `mountinfo` (the format of `/proc/self/mountinfo`)
/// that holds `path`, which must be canonical: the longest mount point that
/// contains it, the later line when one is mounted over another.
fn mount_point_of(path: &Path, mountinfo: &str) -> Option<PathBuf> {
    let mut best: Option<PathBuf> = None;
    for point in mountinfo
        .lines()
        .filter_map(|line| line.split(' ').nth(4))
        .map(unescape)
    {
        let deeper = best
            .as_ref()
            .is_none_or(|b| point.components().count() >= b.components().count());
        if path.starts_with(&point) && deeper {
            best = Some(point);
        }
    }
    best
}

/// A mountinfo field with its octal escapes (`\040` for a space) decoded.
fn unescape(field: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let octal = bytes
            .get(i + 1..i + 4)
            .filter(|_| bytes[i] == b'\\')
            .and_then(|d| std::str::from_utf8(d).ok())
            .and_then(|d| u8::from_str_radix(d, 8).ok());
        match octal {
            Some(byte) => {
                out.push(byte);
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The environment variable that sets `[worker] box_id_lock_dir`.
    const LOCK_DIR_ENV: &str = "BROCCOLI__WORKER__BOX_ID_LOCK_DIR";

    fn no_mounts() -> std::io::Result<String> {
        panic!("this case reads no mounts")
    }

    /// A mountinfo line for a mount at `point`.
    fn mount(id: u32, point: &str) -> String {
        format!("{id} 1 0:{id} / {point} rw,relatime - ext4 /dev/sda{id} rw\n")
    }

    /// The documented single-host native setup: every worker shares the
    /// host's temp dir, so no setting is needed and nothing is checked.
    #[test]
    fn a_native_worker_locks_in_the_temp_dir_by_default() {
        let dir = box_lock_dir(None, true, false, no_mounts).unwrap();
        assert_eq!(dir, std::env::temp_dir().join("broccoli-box-ids"));
    }

    #[test]
    fn a_native_worker_uses_the_dir_it_is_given() {
        let dir = box_lock_dir(Some(Path::new("/srv/ids")), true, false, no_mounts).unwrap();
        assert_eq!(dir, PathBuf::from("/srv/ids"));
    }

    /// The mock sandbox runs nothing under isolate's uids.
    #[test]
    fn a_mock_worker_in_a_container_needs_no_shared_dir() {
        let dir = box_lock_dir(None, false, true, no_mounts).unwrap();
        assert_eq!(dir, std::env::temp_dir().join("broccoli-box-ids"));
    }

    #[test]
    fn an_isolate_worker_in_a_container_refuses_an_unset_dir() {
        let err = box_lock_dir(None, true, true, no_mounts).unwrap_err();
        assert!(matches!(err, BoxLockDirError::Unset), "{err}");
        let message = err.to_string();
        assert!(message.contains(LOCK_DIR_ENV), "{message}");
        assert!(message.contains("worker_box_ids"), "{message}");
    }

    #[test]
    fn an_isolate_worker_in_a_container_refuses_a_dir_on_its_own_filesystem() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("ids");
        let mounts = mount(1, "/") + &mount(2, "/proc");
        let err = box_lock_dir(Some(&dir), true, true, || Ok(mounts)).unwrap_err();
        assert!(
            matches!(&err, BoxLockDirError::ContainerPrivate { dir: d } if *d == dir),
            "{err}"
        );
        assert!(err.to_string().contains(LOCK_DIR_ENV), "{err}");
    }

    /// The shipped templates: a named volume mounted at the lock dir, or at
    /// a directory above it.
    #[test]
    fn an_isolate_worker_in_a_container_accepts_a_dir_under_a_mount() {
        let tmp = tempfile::tempdir().unwrap();
        let volume = tmp.path().canonicalize().unwrap();
        for dir in [volume.clone(), volume.join("box-ids")] {
            let mounts = mount(1, "/") + &mount(2, volume.to_str().unwrap());
            let got = box_lock_dir(Some(&dir), true, true, || Ok(mounts)).unwrap();
            assert_eq!(got, dir);
            assert!(dir.is_dir(), "the dir is created");
        }
    }

    #[test]
    fn unreadable_mounts_refuse_rather_than_guess() {
        let tmp = tempfile::tempdir().unwrap();
        let err = box_lock_dir(Some(tmp.path()), true, true, || {
            Err(std::io::Error::other("no proc"))
        })
        .unwrap_err();
        assert!(matches!(err, BoxLockDirError::Mounts { .. }), "{err}");
    }

    #[test]
    fn the_longest_mount_point_holds_a_path() {
        let mounts = mount(1, "/") + &mount(2, "/var/lib") + &mount(3, "/var/lib/broccoli");
        let at = |p: &str| mount_point_of(Path::new(p), &mounts);
        assert_eq!(
            at("/var/lib/broccoli/box-ids"),
            Some("/var/lib/broccoli".into())
        );
        assert_eq!(at("/var/lib/broccoli2"), Some("/var/lib".into()));
        assert_eq!(at("/tmp/x"), Some("/".into()));
    }

    #[test]
    fn mount_points_are_unescaped_and_later_mounts_win() {
        let mounts = mount(1, "/") + &mount(2, "/srv/box\\040ids") + &mount(3, "/");
        let at = |p: &str| mount_point_of(Path::new(p), &mounts);
        assert_eq!(at("/srv/box ids/x"), Some("/srv/box ids".into()));
        assert_eq!(at("/srv"), Some("/".into()));
    }

    /// Every compose file that runs isolate workers mounts a volume at (or
    /// above) the lock dir it sets, so its workers pass the check.
    #[test]
    fn the_shipped_compose_files_mount_their_lock_dir() {
        for file in [
            "release/docker-compose.worker.yaml.template",
            "docker-compose.e2e.yml",
        ] {
            let path = format!("{}/../../{file}", env!("CARGO_MANIFEST_DIR"));
            let text = std::fs::read_to_string(&path).unwrap();
            let dir = text
                .lines()
                .find_map(|l| l.trim().strip_prefix(&format!("{LOCK_DIR_ENV}:")))
                .unwrap_or_else(|| panic!("{file} sets {LOCK_DIR_ENV}"))
                .trim()
                .trim_matches('"')
                .to_owned();
            let mounted = text.lines().any(|l| {
                l.trim()
                    .strip_prefix("- ")
                    .and_then(|v| v.split(':').nth(1))
                    .is_some_and(|target| Path::new(&dir).starts_with(target))
            });
            assert!(mounted, "{file} mounts no volume at {dir}");
        }
    }
}

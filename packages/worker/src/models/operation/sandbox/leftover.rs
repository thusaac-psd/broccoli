//! Reading what a step left in its box.
//!
//! The box belongs to the program while it runs, so at any path the worker
//! reads afterwards the program may have left nothing, a link to a host file,
//! a FIFO that blocks whoever opens it, or a file it took the read permission
//! from (isolate gives the files back to the worker, their modes unchanged).
//! None of that is the sandbox's failure: every reader of a box goes through
//! [`left_at`], which says what is there, and treats all but a file as the
//! program having written nothing.

use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// What a step left at a path in its box.
#[derive(Debug)]
pub(in crate::models::operation) enum Left {
    /// A regular file inside the box, opened for reading, with its canonical
    /// path.
    File {
        real: PathBuf,
        file: tokio::fs::File,
    },
    /// Nothing: the program can delete any file of its box.
    Missing,
    /// A link, a FIFO, a directory or other special file, a path that leaves
    /// the box, or a file the worker may not read even so. It is never
    /// followed or waited on.
    NotUsable,
}

/// What the program left at `relative` in the box at `base`. `Err` means the
/// box itself could not be inspected: an infrastructure fault.
pub(in crate::models::operation) async fn left_at(
    base: &Path,
    relative: &Path,
) -> std::io::Result<Left> {
    let real_base = tokio::fs::canonicalize(base).await?;
    let path = base.join(relative);
    regain_access(base, relative);
    let found = async {
        if !tokio::fs::symlink_metadata(&path).await?.is_file() {
            return std::io::Result::Ok(Left::NotUsable);
        }
        let real = tokio::fs::canonicalize(&path).await?;
        if !real.starts_with(&real_base) {
            return Ok(Left::NotUsable);
        }
        let file = tokio::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&real)
            .await?;
        if !file.metadata().await?.is_file() {
            return Ok(Left::NotUsable);
        }
        Ok(Left::File { real, file })
    };
    match found.await {
        Ok(left) => Ok(left),
        // A file where the path has a directory leaves nothing at the path.
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(Left::Missing)
        }
        Err(e) if e.kind() == ErrorKind::PermissionDenied => Ok(Left::NotUsable),
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => Ok(Left::NotUsable),
        Err(e) => Err(e),
    }
}

/// Give the worker its access back along `relative` in the box at `base`,
/// which the program may have taken by changing modes: to list and change each
/// directory on the way, the box among them, and to read the file. Only what
/// the worker owns is changed and no link is followed. What cannot be given
/// back is left for the caller to find.
pub(in crate::models::operation) fn regain_access(base: &Path, relative: &Path) {
    // SAFETY: `geteuid` only reads the process's own user id.
    let worker = unsafe { libc::geteuid() };
    let mut path = base.to_path_buf();
    let mut components = relative.components();
    loop {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            return;
        };
        let needed = if meta.is_dir() {
            0o700
        } else if meta.is_file() {
            0o400
        } else {
            return;
        };
        let mode = meta.permissions().mode();
        if mode & needed != needed && meta.uid() == worker {
            let regained = std::fs::Permissions::from_mode(mode | needed);
            if let Err(e) = std::fs::set_permissions(&path, regained) {
                tracing::warn!(path = %path.display(), error = %e, "Could not regain access to a step's file");
                return;
            }
        }
        match components.next() {
            Some(component) => path.push(component),
            None => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().mode() & 0o777
    }

    /// Checked by the modes too: a worker running as root reads whatever they
    /// say.
    #[tokio::test]
    async fn a_file_whose_permissions_the_program_took_is_read() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("box");
        let dir = base.join("sub");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.txt");
        std::fs::write(&file, "output").unwrap();
        for path in [&file, &dir, &base] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o0)).unwrap();
        }

        let left = left_at(&base, Path::new("sub/out.txt")).await.unwrap();

        assert!(matches!(left, Left::File { .. }), "{left:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "output");
        assert_eq!(
            [mode(&base), mode(&dir), mode(&file)],
            [0o700, 0o700, 0o400]
        );
    }

    #[tokio::test]
    async fn regaining_access_follows_no_link() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("box");
        std::fs::create_dir(&base).unwrap();
        let outside = root.path().join("outside");
        std::fs::write(&outside, "host").unwrap();
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o0)).unwrap();
        std::os::unix::fs::symlink(&outside, base.join("out.txt")).unwrap();

        let left = left_at(&base, Path::new("out.txt")).await.unwrap();

        assert!(matches!(left, Left::NotUsable), "{left:?}");
        assert_eq!(mode(&outside), 0);
    }

    #[tokio::test]
    async fn a_file_where_the_path_has_a_directory_leaves_nothing_there() {
        let base = tempfile::tempdir().unwrap();
        std::fs::write(base.path().join("sub"), "").unwrap();
        let left = left_at(base.path(), Path::new("sub/out.txt"))
            .await
            .unwrap();
        assert!(matches!(left, Left::Missing), "{left:?}");
    }
}

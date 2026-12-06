//! Output-capture helpers shared by the sandbox backends.
//!
//! Both the isolate and mock backends report a capped text preview of a
//! step's stdout/stderr, built here so the two cannot drift. The preview keeps
//! every byte's text as captured, NUL included; the database handle replaces
//! NUL when the text is stored (`common::db`).

use std::path::Path;
use tokio::io::AsyncReadExt;

pub(super) const INLINE_OUTPUT_PREVIEW_BYTES: usize = 64 * 1024;

pub(super) fn text_preview_from_bytes(mut bytes: Vec<u8>, truncated: bool) -> String {
    let was_truncated = truncated || bytes.len() > INLINE_OUTPUT_PREVIEW_BYTES;
    if bytes.len() > INLINE_OUTPUT_PREVIEW_BYTES {
        bytes.truncate(INLINE_OUTPUT_PREVIEW_BYTES);
    }

    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if was_truncated {
        text.push_str("\n... (truncated)");
    }
    text
}

/// What a step left at a declared `--stdout`/`--stderr` redirect path.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Redirect {
    /// A regular file inside the box: its capped text preview.
    Text(String),
    /// Nothing is there. The box uid owns the box while the program runs, so the
    /// program itself can delete the file: that is its output, not a fault.
    Missing,
    /// A link, FIFO, directory or other special file, or a path that resolves
    /// outside the box. The program planted it; it is never opened or followed.
    NotRegular,
}

/// Read a redirect file back after a run without trusting anything the program
/// could have changed. The sandboxed program owns the box during its run, so it
/// can replace its redirect file with a symlink to a host file (the worker's own
/// `/proc/self/environ`, holding its credentials) or with a FIFO that blocks any
/// open. Only a regular file whose real path stays inside the box is read, and it
/// is opened with `O_NOFOLLOW | O_NONBLOCK` and checked again on the open handle.
/// An `Err` means the box itself could not be inspected: an infra fault.
pub(super) async fn read_redirect(box_dir: &Path, resolved: &Path) -> std::io::Result<Redirect> {
    let real_box = tokio::fs::canonicalize(box_dir).await?;
    match tokio::fs::symlink_metadata(resolved).await {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return Ok(Redirect::NotRegular),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Redirect::Missing),
        Err(e) => return Err(e),
    }
    match tokio::fs::canonicalize(resolved).await {
        Ok(real) if real.starts_with(&real_box) => {}
        Ok(_) => return Ok(Redirect::NotRegular),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Redirect::Missing),
        Err(e) => return Err(e),
    }
    let mut options = tokio::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = match options.open(resolved).await {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Redirect::Missing),
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Ok(Redirect::NotRegular),
        Err(e) => return Err(e),
    };
    if !file.metadata().await?.file_type().is_file() {
        return Ok(Redirect::NotRegular);
    }
    read_preview_from(file).await.map(Redirect::Text)
}

async fn read_preview_from(file: tokio::fs::File) -> Result<String, std::io::Error> {
    let mut bytes = Vec::with_capacity(INLINE_OUTPUT_PREVIEW_BYTES + 1);
    let mut limited = file.take((INLINE_OUTPUT_PREVIEW_BYTES + 1) as u64);
    limited.read_to_end(&mut bytes).await?;
    let truncated = bytes.len() > INLINE_OUTPUT_PREVIEW_BYTES;
    Ok(text_preview_from_bytes(bytes, truncated))
}

#[cfg(test)]
mod text_preview_tests {
    use super::text_preview_from_bytes;

    #[test]
    fn clean_text_passes_through_unchanged() {
        let out = text_preview_from_bytes(b"999 998 997\n".to_vec(), false);
        assert_eq!(out, "999 998 997\n");
    }

    #[test]
    fn truncated_text_ends_with_the_marker() {
        let out = text_preview_from_bytes(b"a\0b".to_vec(), true);
        assert_eq!(out, "a\0b\n... (truncated)");
    }
}

#[cfg(all(test, unix))]
mod redirect_tests {
    use super::{Redirect, read_redirect};

    fn boxed() -> (tempfile::TempDir, std::path::PathBuf) {
        let root = tempfile::tempdir().expect("tempdir");
        let box_dir = root.path().join("box");
        std::fs::create_dir(&box_dir).expect("box dir");
        (root, box_dir)
    }

    #[tokio::test]
    async fn a_regular_file_in_the_box_is_read() {
        let (_root, box_dir) = boxed();
        std::fs::write(box_dir.join("stderr.txt"), "warning\n").expect("write");
        let read = read_redirect(&box_dir, &box_dir.join("stderr.txt")).await;
        assert_eq!(read.expect("read"), Redirect::Text("warning\n".into()));
    }

    #[tokio::test]
    async fn a_symlink_to_a_host_file_is_never_followed() {
        let (root, box_dir) = boxed();
        let secret = root.path().join("environ");
        std::fs::write(&secret, "SECRET_KEY=hunter2").expect("write");
        std::os::unix::fs::symlink(&secret, box_dir.join("stderr.txt")).expect("link");
        let read = read_redirect(&box_dir, &box_dir.join("stderr.txt")).await;
        assert_eq!(read.expect("read"), Redirect::NotRegular);
    }

    #[tokio::test]
    async fn a_linked_directory_on_the_path_is_never_followed() {
        let (root, box_dir) = boxed();
        let outside = root.path().join("outside");
        std::fs::create_dir(&outside).expect("dir");
        std::fs::write(outside.join("out.txt"), "SECRET").expect("write");
        std::os::unix::fs::symlink(&outside, box_dir.join("sub")).expect("link");
        let read = read_redirect(&box_dir, &box_dir.join("sub/out.txt")).await;
        assert_eq!(read.expect("read"), Redirect::NotRegular);
    }

    #[tokio::test]
    async fn a_fifo_is_reported_without_blocking() {
        let (_root, box_dir) = boxed();
        let fifo = box_dir.join("output.txt");
        let c = std::ffi::CString::new(fifo.to_str().expect("utf8")).expect("cstr");
        // SAFETY: a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o666) }, 0);
        let read = read_redirect(&box_dir, &fifo).await;
        assert_eq!(read.expect("read"), Redirect::NotRegular);
    }

    #[tokio::test]
    async fn a_deleted_file_is_missing_output_not_an_error() {
        let (_root, box_dir) = boxed();
        let read = read_redirect(&box_dir, &box_dir.join("stderr.txt")).await;
        assert_eq!(read.expect("read"), Redirect::Missing);
    }

    #[tokio::test]
    async fn a_box_that_is_gone_is_an_error() {
        let (root, box_dir) = boxed();
        std::fs::remove_dir(&box_dir).expect("rm");
        let gone = root.path().join("box");
        assert!(
            read_redirect(&gone, &gone.join("stderr.txt"))
                .await
                .is_err()
        );
    }
}

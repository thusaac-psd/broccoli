//! Unpacking an uploaded ZIP archive within limits, for every import that
//! reads one (test case uploads, problem packages).
//!
//! An archive's listing states each file's size, but a crafted archive can
//! state anything: the limits here count the bytes each file really unpacks
//! to, as it unpacks, and keep a running total over everything one import
//! unpacks, so a small archive cannot fill the disk however it lies.

use std::io::{Read, Write};

use crate::error::AppError;
use crate::upload_limits::{BULK_TEST_CASE_MAX_TOTAL_DECOMPRESSED_BYTES, LARGE_UPLOAD_LIMIT_BYTES};

/// The most files an uploaded archive may hold.
pub const MAX_ENTRIES: usize = 50_000;

const MIB: u64 = 1024 * 1024;

/// How much one import may unpack: each file, and all of them together.
#[derive(Debug, Clone)]
pub struct UnpackBudget {
    per_file: u64,
    total: u64,
    used: u64,
}

impl Default for UnpackBudget {
    /// The platform's upload limits: 1 GiB a file, 4 GiB in all.
    fn default() -> Self {
        Self::new(
            LARGE_UPLOAD_LIMIT_BYTES as u64,
            BULK_TEST_CASE_MAX_TOTAL_DECOMPRESSED_BYTES,
        )
    }
}

impl UnpackBudget {
    pub fn new(per_file: u64, total: u64) -> Self {
        Self {
            per_file,
            total,
            used: 0,
        }
    }

    /// The bytes unpacked so far.
    pub fn used(&self) -> u64 {
        self.used
    }

    /// Unpacks `entry` (the archive's file `name`) into `out`, at most
    /// `limit` bytes of it when given (a reader that wants only a file's
    /// start), and answers how many bytes it wrote. Fails once the file
    /// unpacks past the per-file limit or everything unpacked so far passes
    /// the total, counting the bytes as they are really unpacked.
    pub fn unpack(
        &mut self,
        name: &str,
        entry: impl Read,
        out: &mut impl Write,
        limit: Option<u64>,
    ) -> Result<u64, AppError> {
        let room = self.per_file.min(self.total.saturating_sub(self.used));
        let cap = limit.map_or(room, |limit| limit.min(room));
        // One byte past the cap tells a file that ends there from one that
        // goes on.
        let mut reader = entry.take(cap.saturating_add(1));
        let mut buf = [0u8; 64 * 1024];
        let mut written: u64 = 0;
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| AppError::Validation(format!("Failed to read '{name}': {e}")))?;
            if n == 0 {
                break;
            }
            let keep = (n as u64).min(cap - written) as usize;
            out.write_all(&buf[..keep])
                .map_err(|e| AppError::Internal(format!("Failed to unpack '{name}': {e}")))?;
            written += keep as u64;
            if keep < n {
                if limit.is_some_and(|limit| limit < room) {
                    // The reader asked for the start only and has it.
                    break;
                }
                self.used += written;
                return Err(if written >= self.per_file {
                    AppError::Validation(format!(
                        "'{name}' unpacks past the {} MiB a file may hold",
                        self.per_file / MIB
                    ))
                } else {
                    AppError::Validation(format!(
                        "The archive unpacks past the {} MiB an upload may hold",
                        self.total / MIB
                    ))
                });
            }
        }
        self.used += written;
        Ok(written)
    }
}

/// Opens `file` as a ZIP archive, refusing one that is not a ZIP archive or
/// lists more than [`MAX_ENTRIES`] files. Blocking.
pub fn open_archive<R: Read + std::io::Seek>(file: R) -> Result<zip::ZipArchive<R>, AppError> {
    let archive = zip::ZipArchive::new(file)
        .map_err(|e| AppError::Validation(format!("The upload is not a ZIP archive: {e}")))?;
    if archive.len() > MAX_ENTRIES {
        return Err(AppError::Validation(format!(
            "The archive holds more than {MAX_ENTRIES} files"
        )));
    }
    Ok(archive)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(budget: &mut UnpackBudget, bytes: &[u8], limit: Option<u64>) -> Result<u64, String> {
        budget
            .unpack("f", bytes, &mut Vec::new(), limit)
            .map_err(|e| format!("{e:?}"))
    }

    #[test]
    fn every_file_counts_toward_one_total() {
        let mut budget = UnpackBudget::new(10, 15);
        assert_eq!(unpack(&mut budget, &[0; 8], None), Ok(8));
        assert_eq!(unpack(&mut budget, &[0; 7], None), Ok(7));
        let err = unpack(&mut budget, &[0; 1], None).unwrap_err();
        assert!(err.contains("archive unpacks past"), "{err}");
    }

    #[test]
    fn a_file_past_the_per_file_limit_is_refused() {
        let mut budget = UnpackBudget::new(10, 100);
        assert_eq!(unpack(&mut budget, &[0; 10], None), Ok(10));
        let err = unpack(&mut budget, &[0; 11], None).unwrap_err();
        assert!(err.contains("'f' unpacks past"), "{err}");
    }

    #[test]
    fn a_reader_that_wants_the_start_gets_it_and_spends_only_that() {
        let mut budget = UnpackBudget::new(10, 100);
        let mut out = Vec::new();
        let n = budget
            .unpack("f", &b"abcdefgh"[..], &mut out, Some(3))
            .unwrap();
        assert_eq!((n, out.as_slice()), (3, &b"abc"[..]));
        assert_eq!(budget.used(), 3);
    }

    #[test]
    fn what_is_not_a_zip_archive_is_refused() {
        let err = format!(
            "{:?}",
            open_archive(std::io::Cursor::new(b"not a zip".to_vec())).unwrap_err()
        );
        assert!(err.contains("not a ZIP archive"), "{err}");
    }
}

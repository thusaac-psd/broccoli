pub const MIB: usize = 1024 * 1024;
pub const GIB: usize = 1024 * MIB;

pub const LARGE_UPLOAD_LIMIT_BYTES: usize = GIB;
pub const LARGE_UPLOAD_LIMIT_MIB: usize = LARGE_UPLOAD_LIMIT_BYTES / MIB;

pub const BULK_TEST_CASE_MAX_TOTAL_DECOMPRESSED_BYTES: u64 = 4 * GIB as u64;
pub const BULK_TEST_CASE_MAX_TOTAL_DECOMPRESSED_MIB: u64 =
    BULK_TEST_CASE_MAX_TOTAL_DECOMPRESSED_BYTES / MIB as u64;

/// Body limit for a JSON request carrying source files (submissions, code
/// runs). `submission.max_size` bounds the files' decoded content, which the
/// handler checks and answers with a validation error naming the sizes; the
/// body carries that content JSON-encoded. The limit is twice the content,
/// plus room for the envelope, which holds any source whose encoding at most
/// doubles it: text as browsers and serde_json send it, where a newline, tab,
/// quote or backslash takes two bytes and other characters go as UTF-8. A
/// source dense in other control bytes (`\u00XX`, six bytes each), or one a
/// client sends with non-ASCII escaped as `\uXXXX` (three times its UTF-8),
/// can exceed it and is refused as an oversized body instead of by the
/// handler's size check.
pub const fn source_request_limit_bytes(submission_max_size: usize) -> usize {
    submission_max_size.saturating_mul(2).saturating_add(4096)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_at_the_size_limit_fits_the_body_limit_however_it_is_escaped() {
        let max_size = 64 * 1024;
        for byte in ["\n", "\t", "\"", "\\", "a", "中"] {
            let content = byte.repeat(max_size / byte.len());
            assert!(content.len() <= max_size);
            let body = serde_json::json!({
                "language": "cpp",
                "files": [{"filename": "main.cpp", "content": content}],
            })
            .to_string();
            assert!(
                body.len() <= source_request_limit_bytes(max_size),
                "{byte:?}: a {}-byte body over a limit of {}",
                body.len(),
                source_request_limit_bytes(max_size)
            );
        }
    }
}

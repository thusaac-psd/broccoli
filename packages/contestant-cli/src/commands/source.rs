//! The source files a command sends or runs.

use std::path::Path;

use anyhow::{Context, bail};
use broccoli_cli_core::api::submission::SubmissionFileDto;
use console::style;

/// Reads `paths` as `submit` and `test` take them, in order.
pub fn read_files(paths: &[String]) -> anyhow::Result<Vec<SubmissionFileDto>> {
    paths
        .iter()
        .map(|path| {
            let bytes = std::fs::read(path).with_context(|| format!("Failed to read: {path}"))?;
            let (content, replaced) = decode(path, bytes)?;
            if replaced {
                eprintln!(
                    "{}  {path} is not saved as UTF-8: its other characters read as \u{FFFD}. \
                     That is harmless in comments; if your program prints them, save the file \
                     as UTF-8 first.",
                    style("!").yellow().bold()
                );
            }
            let filename = Path::new(path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            Ok(SubmissionFileDto { filename, content })
        })
        .collect()
}

/// A source file's text, and whether bytes that are not UTF-8 were replaced
/// in it. A file in another encoding (GBK comments, say) is taken as the web
/// app takes it; one that is no text in any ASCII-based encoding, a compiled
/// program or UTF-16, is refused.
fn decode(path: &str, bytes: Vec<u8>) -> anyhow::Result<(String, bool)> {
    if bytes.contains(&0) {
        bail!("{path} is not a UTF-8 text file. Save it as UTF-8 and try again.");
    }
    Ok(match String::from_utf8(bytes) {
        Ok(text) => (text, false),
        Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_in_another_encoding_is_taken_with_a_warning() {
        let gbk = b"// \xc4\xe3\xba\xc3\nint main() {}\n".to_vec();
        let (text, replaced) = decode("a.cpp", gbk).unwrap();
        assert!(replaced);
        assert!(text.ends_with("\nint main() {}\n"), "{text}");

        let utf8 = "// 你好\n".to_string();
        assert_eq!(
            decode("a.cpp", utf8.clone().into_bytes()).unwrap(),
            (utf8, false)
        );
    }

    #[test]
    fn a_file_that_is_no_text_says_to_save_it_as_utf_8() {
        let utf16 = "int main".encode_utf16().flat_map(u16::to_le_bytes);
        let err = decode("a.cpp", utf16.collect()).unwrap_err().to_string();
        assert!(err.contains("a.cpp") && err.contains("UTF-8"), "{err}");
    }
}

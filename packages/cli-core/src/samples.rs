//! A problem's samples as the CLI keeps them on disk: the server's whole
//! answer as `samples.json`, which `broccoli test --local` reads back
//! offline with how the samples are checked, and each sample as files a
//! contestant reads (`samples/1.in`, `samples/1.out`, `samples/1.md`).

use std::path::Path;

use anyhow::Context;

use crate::api::problem::ProblemSamplesResponse;

/// The file holding the server's answer, under a problem's directory.
const ANSWER_FILE: &str = "samples.json";

/// Write `answer` under `dir`: its JSON copy and one file per sample part.
pub fn write(dir: &Path, answer: &ProblemSamplesResponse) -> anyhow::Result<()> {
    let samples_dir = dir.join("samples");
    std::fs::create_dir_all(&samples_dir)
        .with_context(|| format!("create {}", samples_dir.display()))?;
    for (i, sample) in answer.samples.iter().enumerate() {
        let n = i + 1;
        std::fs::write(samples_dir.join(format!("{n}.in")), &sample.input)?;
        std::fs::write(samples_dir.join(format!("{n}.out")), &sample.output)?;
        if let Some(note) = sample
            .description
            .as_deref()
            .map(str::trim)
            .filter(|note| !note.is_empty())
        {
            std::fs::write(samples_dir.join(format!("{n}.md")), note)?;
        }
    }
    std::fs::write(dir.join(ANSWER_FILE), serde_json::to_vec_pretty(answer)?)?;
    Ok(())
}

/// The answer [`write()`] left under `dir`, or `None` when there is none.
pub fn read(dir: &Path) -> Option<ProblemSamplesResponse> {
    let bytes = std::fs::read(dir.join(ANSWER_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::problem::SampleCase;
    use broccoli_api_types::problem::SampleCheck;

    fn answer(sample_check: SampleCheck) -> ProblemSamplesResponse {
        ProblemSamplesResponse {
            samples: vec![SampleCase {
                input: "1 2\n".into(),
                output: "3\n".into(),
                description: Some("Add them.".into()),
            }],
            sample_check,
        }
    }

    /// The cache keeps how the samples are checked, so an offline
    /// `--local` refuses a server-only problem as an online one does.
    #[test]
    fn the_cache_reads_back_the_samples_and_how_they_are_checked() {
        for check in [SampleCheck::StdioDiff, SampleCheck::ServerOnly] {
            let dir = tempfile::tempdir().unwrap();
            write(dir.path(), &answer(check)).unwrap();
            let read = read(dir.path()).expect("the cached answer");
            assert_eq!(read.sample_check, check);
            assert_eq!(read.samples.len(), 1);
            assert_eq!(read.samples[0].output, "3\n");
            assert_eq!(
                std::fs::read_to_string(dir.path().join("samples/1.in")).unwrap(),
                "1 2\n"
            );
            assert_eq!(
                std::fs::read_to_string(dir.path().join("samples/1.md")).unwrap(),
                "Add them."
            );
        }
    }

    /// Sample files without the answer beside them say nothing of how the
    /// samples are checked, so they are no cache.
    #[test]
    fn sample_files_alone_are_no_cache() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &answer(SampleCheck::StdioDiff)).unwrap();
        std::fs::remove_file(dir.path().join(ANSWER_FILE)).unwrap();
        assert!(read(dir.path()).is_none());
    }
}

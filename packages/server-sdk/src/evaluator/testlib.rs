//! testlib's verdict protocol: what a testlib checker or interactor means
//! by its exit code and the outcome line it writes to stderr. Every plugin
//! that runs a testlib program reads it through this one mapping.

use super::score::credit;
use crate::types::{CheckerVerdict, Verdict};

/// The verdict a testlib program's exit code and stderr give: a checker's
/// (`registerTestlibCmd`) or an interactor's (`registerInteraction`), which
/// share testlib's exit codes and its `points` line.
pub fn verdict_of_exit(exit_code: i32, stderr: &str) -> CheckerVerdict {
    match exit_code {
        0 => CheckerVerdict {
            checker_failure: None,
            verdict: Verdict::Accepted,
            score: 1.0,
            message: message_of(stderr),
        },
        1 => CheckerVerdict {
            checker_failure: None,
            verdict: Verdict::WrongAnswer,
            score: 0.0,
            message: message_of(stderr),
        },
        2 => CheckerVerdict {
            checker_failure: None,
            verdict: Verdict::WrongAnswer,
            score: 0.0,
            message: message_of(stderr).or_else(|| Some("Presentation error".into())),
        },
        // testlib _fail: the program declares its own failure, which every
        // attempt repeats.
        3 => checker_failure(
            message_of(stderr)
                .unwrap_or_else(|| "Checker reported judge failure (exit code 3)".into()),
        ),
        // testlib DIRT_EXIT_CODE (4). Emitted by testlib's OWN epilogue when a
        // checker reports _ok/_points/_partially but the participant left extra
        // unread non-whitespace output ("Extra information in the output file").
        // This is the DEFAULT behavior (no -D flags; only EJUDGE remaps it to 6),
        // so any fixed-read checker rejecting trailing junk lands here. It is a
        // REJECTION of the participant output, not a judge failure -- testlib does
        // NOT downgrade _dirt to _pe.
        4 => CheckerVerdict {
            checker_failure: None,
            verdict: Verdict::WrongAnswer,
            score: 0.0,
            message: message_of(stderr)
                .or_else(|| Some("Extra information in the output file".into())),
        },
        // testlib UNEXPECTED_EOF_EXIT_CODE (8). Only emitted when the checker is
        // built with -DENABLE_UNEXPECTED_EOF; otherwise testlib downgrades an
        // unexpected EOF to _pe -> exit 2 (handled above). The participant output
        // ended before the checker could read an expected token: a rejection, not
        // a judge failure.
        8 => CheckerVerdict {
            checker_failure: None,
            verdict: Verdict::WrongAnswer,
            score: 0.0,
            message: message_of(stderr)
                .or_else(|| Some("Unexpected end of the participant output".into())),
        },
        // A partial score; a checker that names no score from 0 to 1 fails
        // itself.
        7 => match parse_partial(stderr) {
            Ok((score, msg)) => CheckerVerdict {
                checker_failure: None,
                verdict: if score >= 1.0 {
                    Verdict::Accepted
                } else {
                    Verdict::WrongAnswer
                },
                score,
                message: msg,
            },
            Err(why) => checker_failure(format!("Checker exited with code 7, but {why}")),
        },
        // The checker program itself failed, which every attempt repeats.
        other => checker_failure(format!(
            "Checker exited with code {other}, which testlib gives no meaning"
        )),
    }
}

/// A system error that is the checker's own failure, which every attempt
/// repeats, so it stands.
fn checker_failure(failure: String) -> CheckerVerdict {
    CheckerVerdict {
        checker_failure: Some(failure.clone()),
        verdict: Verdict::SystemError,
        score: 0.0,
        message: Some(failure),
    }
}

fn message_of(stderr: &str) -> Option<String> {
    let msg = stderr.trim();
    if msg.is_empty() {
        None
    } else {
        Some(truncate(msg, 1024))
    }
}

/// The score and the message of a `points` line, or why it gives none.
fn parse_partial(stderr: &str) -> Result<(f64, Option<String>), String> {
    let line = stderr.lines().next().unwrap_or("").trim();
    let rest = line
        .strip_prefix("points ")
        .or_else(|| line.strip_prefix("points\t"))
        .unwrap_or(line)
        .trim_start();
    let token = rest.split_whitespace().next().unwrap_or("");
    let score = credit(token)?;
    let message = rest[token.len()..].trim();
    let message = (!message.is_empty()).then(|| truncate(message, 1024));
    Ok((score, message))
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let truncated: String = s.chars().take(max_chars).collect();
        format!("{truncated}... (truncated)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_0_accepted() {
        let v = verdict_of_exit(0, "ok answer is correct\n");
        assert_eq!(v.verdict, Verdict::Accepted);
        assert_eq!(v.score, 1.0);
    }

    #[test]
    fn exit_1_wrong_answer() {
        let v = verdict_of_exit(1, "wrong answer expected 42, got 43\n");
        assert_eq!(v.verdict, Verdict::WrongAnswer);
        assert_eq!(v.score, 0.0);
        assert!(v.message.unwrap().contains("expected 42"));
    }

    #[test]
    fn exit_2_presentation_error() {
        let v = verdict_of_exit(2, "");
        assert_eq!(v.verdict, Verdict::WrongAnswer);
        assert!(v.message.unwrap().contains("Presentation error"));
    }

    /// A checker that exits 7 without a finite score misbehaves on its own:
    /// every attempt repeats it, so the checker failure stands.
    #[test]
    fn a_partial_score_exit_without_a_finite_score_is_a_checker_failure() {
        for stderr in ["points abc\n", "points nan\n", ""] {
            let v = verdict_of_exit(7, stderr);
            assert_eq!(v.verdict, Verdict::SystemError, "{stderr:?}");
            assert!(v.checker_failure.is_some(), "{stderr:?}: {v:?}");
        }
        let v = verdict_of_exit(7, "points 0.25 close\n");
        assert_eq!(v.verdict, Verdict::WrongAnswer);
        assert_eq!(v.checker_failure, None);
    }

    /// testlib's `_fail` is the program declaring its own failure, which
    /// every attempt repeats: it stands as the problem's failure.
    #[test]
    fn a_fail_exit_is_the_checkers_own_failure() {
        let v = verdict_of_exit(3, "FAIL checker bug\n");
        assert_eq!(v.verdict, Verdict::SystemError);
        assert_eq!(v.score, 0.0);
        assert!(
            v.checker_failure
                .as_deref()
                .is_some_and(|f| f.contains("checker bug")),
            "{v:?}"
        );
    }

    #[test]
    fn exit_4_dirt_is_wrong_answer() {
        // testlib's DIRT_EXIT_CODE: checker accepted but the participant left
        // extra unread output. A rejection (WrongAnswer), NOT a SystemError.
        let v = verdict_of_exit(
            4,
            "wrong output format Extra information in the output file\n",
        );
        assert_eq!(v.verdict, Verdict::WrongAnswer);
        assert_eq!(v.score, 0.0);
        assert!(v.message.unwrap().contains("Extra information"));
    }

    #[test]
    fn exit_4_dirt_default_message() {
        let v = verdict_of_exit(4, "   ");
        assert_eq!(v.verdict, Verdict::WrongAnswer);
        assert_eq!(v.message.unwrap(), "Extra information in the output file");
    }

    #[test]
    fn exit_8_unexpected_eof_is_wrong_answer() {
        // UNEXPECTED_EOF_EXIT_CODE (checker built with -DENABLE_UNEXPECTED_EOF):
        // participant output ended early. A rejection, NOT a SystemError.
        let v = verdict_of_exit(8, "");
        assert_eq!(v.verdict, Verdict::WrongAnswer);
        assert_eq!(v.score, 0.0);
        assert!(v.message.unwrap().contains("Unexpected end"));
    }

    #[test]
    fn unknown_code_stays_system_error() {
        // A code testlib gives no meaning is never a guessed verdict.
        for code in [5, 6, 16, 99] {
            let v = verdict_of_exit(code, "");
            assert_eq!(v.verdict, Verdict::SystemError, "code {code}");
            assert_eq!(v.score, 0.0, "code {code}");
        }
    }

    #[test]
    fn exit_7_partial() {
        let v = verdict_of_exit(7, "points 0.5 partially correct\n");
        assert_eq!(v.verdict, Verdict::WrongAnswer);
        assert_eq!(v.score, 0.5);
        assert_eq!(v.message.unwrap(), "partially correct");
    }

    #[test]
    fn exit_7_full_score() {
        let v = verdict_of_exit(7, "points 1.0 perfect\n");
        assert_eq!(v.verdict, Verdict::Accepted);
        assert_eq!(v.score, 1.0);
    }

    /// `quitp(30, ...)` means 30 points on another judge: it fails the
    /// checker with the value and the scale instead of giving full marks.
    #[test]
    fn a_partial_score_outside_0_to_1_is_a_checker_failure() {
        for (stderr, value) in [("points 30 of 100\n", "30"), ("points -0.5\n", "-0.5")] {
            let v = verdict_of_exit(7, stderr);
            assert_eq!(v.verdict, Verdict::SystemError, "{stderr:?}");
            assert_eq!(v.score, 0.0, "{stderr:?}");
            let failure = v.checker_failure.expect(stderr);
            assert!(
                failure.contains(value) && failure.contains("from 0 to 1"),
                "{failure}"
            );
        }
    }
}

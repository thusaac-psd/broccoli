//! Who sees a system error's diagnostics.
//!
//! The error message of a judgement or code run that ended as a system error,
//! and the output and checker message of a test case judged `SystemError`,
//! describe the platform (task ids, worker paths, settings), not the
//! submission. They are for operators (`system:view`) and the logs. Anyone
//! else sees the verdict and the judgement id, which the web app shows with a
//! generic explanation to quote to staff.

use broccoli_server_sdk::permissions as perm;
use common::{SubmissionStatus, Verdict};

use crate::error::HostCode;
use crate::extractors::auth::AuthUser;

/// Whether a response carries system-error diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diagnostics {
    Shown,
    Hidden,
}

impl Diagnostics {
    pub fn shown_if(shown: bool) -> Self {
        if shown { Self::Shown } else { Self::Hidden }
    }

    /// What `viewer` sees.
    pub fn for_viewer(viewer: &AuthUser) -> Self {
        Self::shown_if(viewer.has_permission(perm::SYSTEM_VIEW))
    }

    /// `text`, unless it is a hidden diagnostic of an outcome that
    /// `is_system_error`.
    pub fn filter<T>(self, is_system_error: bool, text: Option<T>) -> Option<T> {
        match self {
            Self::Hidden if is_system_error => None,
            Self::Hidden | Self::Shown => text,
        }
    }

    /// The error code of an outcome, as [`Self::filter`] shows its text, but
    /// for a code about what the viewer sent, which they need to fix it
    /// (`HostCode::is_about_the_input`).
    pub fn filter_code(self, is_system_error: bool, code: Option<String>) -> Option<String> {
        let about_input = code
            .as_deref()
            .and_then(HostCode::of)
            .is_some_and(HostCode::is_about_the_input);
        self.filter(is_system_error && !about_input, code)
    }

    /// `value`, a detail the platform decided (the worker a submission is
    /// pinned to), when the viewer operates the platform; whatever the
    /// outcome, no one else sees it.
    pub fn platform<T>(self, value: Option<T>) -> Option<T> {
        match self {
            Self::Shown => value,
            Self::Hidden => None,
        }
    }

    /// SQL: the output columns of the result row `table` may be shown.
    pub fn sql_result_shown(self, table: &str) -> String {
        match self {
            Self::Shown => "TRUE".into(),
            Self::Hidden => format!(
                "{table}.verdict IS DISTINCT FROM '{}'",
                Verdict::SystemError
            ),
        }
    }
}

/// Whether a judged outcome is a system error, in either shape: a
/// `SystemError` status, or a plugin's `SystemError` verdict.
pub fn is_system_error(status: &SubmissionStatus, verdict: Option<&Verdict>) -> bool {
    *status == SubmissionStatus::SystemError || verdict == Some(&Verdict::SystemError)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_system_errors_text_is_hidden() {
        assert_eq!(Diagnostics::Hidden.filter(true, Some("worker path")), None);
        assert_eq!(
            Diagnostics::Hidden.filter(false, Some("wrong answer")),
            Some("wrong answer")
        );
        assert_eq!(
            Diagnostics::Shown.filter(true, Some("worker path")),
            Some("worker path")
        );
    }

    #[test]
    fn a_system_errors_code_shows_only_when_it_is_about_the_input() {
        let code = |c: &str| Some(c.to_string());
        for (diagnostics, given, shown) in [
            (Diagnostics::Hidden, "CUSTOM_INPUT_REJECTED", true),
            (Diagnostics::Hidden, "CHECKER_FAILED", false),
            (Diagnostics::Hidden, "judge.CUSTOM_INPUT_REJECTED", false),
            (Diagnostics::Shown, "CHECKER_FAILED", true),
        ] {
            assert_eq!(
                diagnostics.filter_code(true, code(given)).is_some(),
                shown,
                "{diagnostics:?} {given}"
            );
        }
    }

    #[test]
    fn both_shapes_of_a_system_error_count() {
        assert!(is_system_error(&SubmissionStatus::SystemError, None));
        assert!(is_system_error(
            &SubmissionStatus::Judged,
            Some(&Verdict::SystemError)
        ));
        assert!(!is_system_error(
            &SubmissionStatus::Judged,
            Some(&Verdict::WrongAnswer)
        ));
    }
}

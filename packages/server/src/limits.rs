//! The limits a client checks before it sends a request, by the names it
//! knows them under. The API document lists them as `x-limits`, and the web
//! SDK's `API_LIMITS` is generated from that, so a form, a page size or a
//! batch in the browser never holds a number of its own.

use crate::handlers::{alert_channels, archive, contest, live, system, telemetry};
use crate::models::shared::{self, PageWindow};
use crate::models::{clarification, code_run, contest as contests, problem, submission, user};
use crate::services::listed_rows;
use crate::upload_limits;

/// One limit.
pub struct Limit {
    /// Its key in the web SDK's `API_LIMITS`.
    pub name: &'static str,
    /// Its value, in the unit `about` names.
    pub value: u64,
    /// What it bounds: its documentation in the web SDK.
    pub about: &'static str,
}

const fn limit(name: &'static str, value: u64, about: &'static str) -> Limit {
    Limit { name, value, about }
}

/// Every limit a client checks for itself. The server checks each one too.
pub const LIMITS: &[Limit] = &[
    limit(
        "usernameMaxChars",
        user::USERNAME_MAX_CHARS as u64,
        "The longest username, in characters.",
    ),
    limit(
        "displayNameMaxChars",
        user::DISPLAY_NAME_MAX_CHARS as u64,
        "The longest display name, in characters.",
    ),
    limit(
        "passwordMinBytes",
        *user::PASSWORD_BYTES.start() as u64,
        "The shortest password, in UTF-8 bytes.",
    ),
    limit(
        "passwordMaxBytes",
        *user::PASSWORD_BYTES.end() as u64,
        "The longest password, in UTF-8 bytes.",
    ),
    limit(
        "createUsersMax",
        user::BULK_CREATE_USERS_MAX as u64,
        "The most accounts one import request creates.",
    ),
    limit(
        "titleMaxChars",
        shared::TITLE_MAX_CHARS as u64,
        "The longest title of a problem or a contest, in characters.",
    ),
    limit(
        "problemLabelMaxChars",
        contests::PROBLEM_LABEL_MAX_CHARS as u64,
        "The longest label of a problem in a contest, in characters.",
    ),
    limit(
        "customTestCasesMax",
        code_run::CUSTOM_TEST_CASES_MAX as u64,
        "The most custom test cases one test run takes.",
    ),
    limit(
        "customTestCaseMaxBytes",
        code_run::CUSTOM_TEST_CASE_MAX_BYTES as u64,
        "The most input, or expected output, of one custom test case, in UTF-8 bytes.",
    ),
    limit(
        "pageMax",
        PageWindow::MAX_PER_PAGE,
        "The most rows one page of a list holds.",
    ),
    limit(
        "scoreboardPageMax",
        listed_rows::MAX_PER_PAGE,
        "The most rows one page of a scoreboard holds.",
    ),
    limit(
        "timeLimitMinMs",
        *problem::TIME_LIMIT_MS.start() as u64,
        "The shortest time limit of a problem, in milliseconds.",
    ),
    limit(
        "timeLimitMaxMs",
        *problem::TIME_LIMIT_MS.end() as u64,
        "The longest time limit of a problem, in milliseconds.",
    ),
    limit(
        "memoryLimitMinKb",
        *problem::MEMORY_LIMIT_KB.start() as u64,
        "The smallest memory limit of a problem, in KiB.",
    ),
    limit(
        "memoryLimitMaxKb",
        *problem::MEMORY_LIMIT_KB.end() as u64,
        "The largest memory limit of a problem, in KiB.",
    ),
    limit(
        "testCaseScoreMax",
        *problem::TEST_CASE_SCORE.end() as u64,
        "The most points one test case is worth.",
    ),
    limit(
        "testCaseLabelMaxChars",
        problem::TEST_CASE_LABEL_MAX_CHARS as u64,
        "The longest label of a test case, in characters.",
    ),
    limit(
        "testCaseDescriptionMaxChars",
        problem::MAX_TEST_CASE_DESCRIPTION_CHARS as u64,
        "The longest description of a test case, in characters.",
    ),
    limit(
        "uploadMaxBytes",
        upload_limits::LARGE_UPLOAD_LIMIT_BYTES as u64,
        "The largest file an upload carries, in bytes.",
    ),
    limit(
        "seatFieldMaxChars",
        contests::SEAT_FIELD_MAX_CHARS as u64,
        "The longest room, seat or machine name, in characters.",
    ),
    limit(
        "organizationMaxChars",
        contests::ORGANIZATION_MAX_CHARS as u64,
        "The longest organization of a team, in characters.",
    ),
    limit(
        "shortNameMaxChars",
        contests::SHORT_NAME_MAX_CHARS as u64,
        "The longest short name of a team, in characters.",
    ),
    limit(
        "pronunciationMaxChars",
        contests::PRONUNCIATION_MAX_CHARS as u64,
        "The longest pronunciation of a team's name, in characters.",
    ),
    limit(
        "membersMax",
        contests::MEMBERS_MAX as u64,
        "The most members one team lists.",
    ),
    limit(
        "memberNameMaxChars",
        contests::MEMBER_NAME_MAX_CHARS as u64,
        "The longest name of a team's member, in characters.",
    ),
    limit(
        "participantBatchMax",
        contests::PARTICIPANT_BATCH_MAX as u64,
        "The most participants one batch change reaches.",
    ),
    limit(
        "extraTimeMaxSeconds",
        contests::MAX_EXTRA_SECONDS as u64,
        "The most extra time a contestant has, in seconds.",
    ),
    limit(
        "lateStartMaxSeconds",
        contests::MAX_START_OFFSET_SECONDS as u64,
        "The largest late start of a contestant, in seconds.",
    ),
    limit(
        "timeReasonMaxChars",
        contests::TIME_ADJUSTMENT_REASON_MAX_CHARS as u64,
        "The longest reason for a change of time, in characters.",
    ),
    limit(
        "pauseReasonMaxChars",
        contests::PAUSE_REASON_MAX_CHARS as u64,
        "The longest reason for a pause, in characters.",
    ),
    limit(
        "disqualificationReasonMaxChars",
        contests::DISQUALIFICATION_REASON_MAX_CHARS as u64,
        "The longest reason for a disqualification, in characters.",
    ),
    limit(
        "teamImageMaxBytes",
        contest::TEAM_IMAGE_MAX_BYTES as u64,
        "The largest team picture, in bytes.",
    ),
    limit(
        "archiveContestsMax",
        archive::MAX_CONTESTS as u64,
        "The most contests one archive holds.",
    ),
    limit(
        "bulkRejudgeMax",
        submission::MAX_BULK_REJUDGE_IDS as u64,
        "The most submissions one rejudge request takes.",
    ),
    limit(
        "messageMaxChars",
        clarification::MESSAGE_MAX_CHARS as u64,
        "The longest question, announcement, answer or reply, in characters.",
    ),
    limit(
        "answerQuestionsMax",
        clarification::ANSWER_MANY_MAX as u64,
        "The most questions one answer goes to.",
    ),
    limit(
        "claimLapseSecs",
        clarification::CLAIM_LAPSE_SECS as u64,
        "How long a judge's claim on a question holds without activity, in seconds.",
    ),
    limit(
        "cannedReplyTitleMaxChars",
        clarification::TEMPLATE_TITLE_MAX_CHARS as u64,
        "The longest title of a canned reply, in characters.",
    ),
    limit(
        "alertChannelNameMaxChars",
        alert_channels::NAME_MAX as u64,
        "The longest name of an alert channel, in characters.",
    ),
    limit(
        "holdReasonMaxChars",
        system::HOLD_REASON_MAX_CHARS as u64,
        "The longest reason for holding judging, in characters.",
    ),
    limit(
        "reportMessageMaxChars",
        telemetry::ISSUE_SUMMARY_CHARS as u64,
        "The most characters of a problem report's message that are kept.",
    ),
    limit(
        "reportScreenshotMaxBytes",
        telemetry::SCREENSHOT_MAX_BYTES as u64,
        "The largest screenshot a problem report attaches, in bytes.",
    ),
    limit(
        "joinedContestsMax",
        live::MAX_JOINED_CONTESTS as u64,
        "The most contests one live stream joins.",
    ),
];

/// [`LIMITS`] as the API document lists them: each name with its value and
/// what it bounds.
pub(crate) fn document() -> serde_json::Value {
    LIMITS
        .iter()
        .map(|limit| {
            let entry = serde_json::json!({ "value": limit.value, "description": limit.about });
            (limit.name.to_owned(), entry)
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The document keys limits by name, so one listed twice would hide the
    /// other.
    #[test]
    fn every_limit_is_in_the_document() {
        let document: serde_json::Value = serde_json::from_str(&crate::openapi_json()).unwrap();
        assert_eq!(
            document["x-limits"].as_object().unwrap().len(),
            LIMITS.len()
        );
        for limit in LIMITS {
            assert_eq!(document["x-limits"][limit.name]["value"], limit.value);
        }
    }
}

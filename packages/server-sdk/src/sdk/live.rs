use crate::error::SdkError;
use crate::types::host_io::LiveAudience;

/// Live updates (manifest permission `"live"`): tell a contest's pages, or
/// the site's pages outside any contest, that one of this plugin's topics
/// changed, so they read it again now instead
/// of on their next poll. A page hears it as `<plugin_id>.<name>` (the web
/// SDK's `useLiveTopic`). The event carries nothing but the topic: the page
/// reads the change through this plugin's routes, so it shows each viewer
/// only what those routes do. Nothing is sent while an admin has live
/// updates off, and pages keep polling slowly either way, so a publish is a
/// hint, never the only way a change is seen.
pub struct Live {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) inner: LiveMock,
}

impl Live {
    pub fn new() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            inner: LiveMock::default(),
        }
    }
}

impl Default for Live {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_arch = "wasm32")]
impl Live {
    /// Tell the pages of `contest_id` that `name` changed: 1 to 40 of
    /// `a-z`, `0-9`, `_` and `-`. `audience` says who may hear of it.
    pub fn publish(
        &self,
        contest_id: i32,
        name: &str,
        audience: LiveAudience,
    ) -> Result<(), SdkError> {
        self.send(Some(contest_id), name, audience)
    }

    /// Tell the site's pages outside any contest (an admin list, a station
    /// page) that `name` changed. `audience` says who may hear of it: most
    /// often the viewers holding a permission.
    pub fn publish_site(&self, name: &str, audience: LiveAudience) -> Result<(), SdkError> {
        self.send(None, name, audience)
    }

    /// Tell the host that what this contest type's `results_hold` query
    /// answers for `contest_id` changed (a reveal, a new freeze length, a
    /// feedback level): every server drops the rule it keeps and asks again.
    /// A contest type calls it whenever anything its rule reads changes;
    /// without it a server reads the old rule for up to ten seconds.
    pub fn hold_changed(&self, contest_id: i32) -> Result<(), SdkError> {
        let input = crate::types::host_io::HoldChangedInput { contest_id };
        unsafe { crate::host::raw::live_hold_changed(serde_json::to_string(&input)?)? };
        Ok(())
    }

    fn send(
        &self,
        contest_id: Option<i32>,
        name: &str,
        audience: LiveAudience,
    ) -> Result<(), SdkError> {
        let input = crate::types::host_io::LivePublishInput {
            contest_id,
            name: name.to_string(),
            audience,
        };
        unsafe { crate::host::raw::live_publish(serde_json::to_string(&input)?)? };
        Ok(())
    }
}

/// Host-target mock for [`Live`]: records what a plugin published.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(super) struct LiveMock {
    published: std::sync::Mutex<Vec<crate::types::host_io::LivePublishInput>>,
    hold_changed: std::sync::Mutex<Vec<i32>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Live {
    pub fn publish(
        &self,
        contest_id: i32,
        name: &str,
        audience: LiveAudience,
    ) -> Result<(), SdkError> {
        self.record(Some(contest_id), name, audience)
    }

    pub fn publish_site(&self, name: &str, audience: LiveAudience) -> Result<(), SdkError> {
        self.record(None, name, audience)
    }

    fn record(
        &self,
        contest_id: Option<i32>,
        name: &str,
        audience: LiveAudience,
    ) -> Result<(), SdkError> {
        self.inner
            .published
            .lock()
            .expect("the mock's lock is not poisoned")
            .push(crate::types::host_io::LivePublishInput {
                contest_id,
                name: name.to_string(),
                audience,
            });
        Ok(())
    }

    pub fn hold_changed(&self, contest_id: i32) -> Result<(), SdkError> {
        self.inner
            .hold_changed
            .lock()
            .expect("the mock's lock is not poisoned")
            .push(contest_id);
        Ok(())
    }

    /// The contests the plugin said its results hold changed for, oldest
    /// first.
    pub fn holds_changed(&self) -> Vec<i32> {
        self.inner
            .hold_changed
            .lock()
            .expect("the mock's lock is not poisoned")
            .clone()
    }

    /// What the plugin published, oldest first.
    pub fn published(&self) -> Vec<crate::types::host_io::LivePublishInput> {
        self.inner
            .published
            .lock()
            .expect("the mock's lock is not poisoned")
            .clone()
    }
}

impl Live {
    /// An `after_judging` hook that tells every page of the submission's
    /// contest that `name` changed: for a view, such as a board, that any
    /// result in the contest may change. Returns the hook's answer.
    pub fn announce_after_judging(&self, input: &str, name: &str) -> Result<String, SdkError> {
        let event: crate::types::AfterJudgingEvent = serde_json::from_str(input)?;
        self.announce_to_contest(event.contest_id, name)
    }

    /// An `after_submission` hook that tells every page of the submission's
    /// contest that `name` changed: for a view, such as a board or a run
    /// feed, that shows a submission while it waits for its result.
    /// Returns the hook's answer.
    pub fn announce_after_submission(&self, input: &str, name: &str) -> Result<String, SdkError> {
        let event: crate::types::AfterSubmissionEvent = serde_json::from_str(input)?;
        self.announce_to_contest(event.contest_id, name)
    }

    fn announce_to_contest(&self, contest_id: Option<i32>, name: &str) -> Result<String, SdkError> {
        if let Some(contest_id) = contest_id {
            self.publish(contest_id, name, LiveAudience::Contest)?;
        }
        Ok(serde_json::to_string(&crate::types::HookResponse::pass())?)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn a_result_in_a_contest_announces_the_view_and_one_outside_none() {
        let live = Live::new();
        let in_contest =
            r#"{"submission_id":1,"user_id":2,"problem_id":3,"contest_id":4,"verdict":"Accepted"}"#;
        let practice = r#"{"submission_id":5,"user_id":2,"problem_id":3,"verdict":"Accepted"}"#;
        live.announce_after_judging(in_contest, "board").unwrap();
        live.announce_after_judging(practice, "board").unwrap();
        let published = live.published();
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].contest_id, Some(4));
        assert_eq!(published[0].name, "board");
        assert_eq!(published[0].audience, LiveAudience::Contest);
    }

    #[test]
    fn a_submission_in_a_contest_announces_the_view_and_one_outside_none() {
        let live = Live::new();
        let in_contest =
            r#"{"submission_id":1,"user_id":2,"problem_id":3,"contest_id":4,"language":"cpp"}"#;
        let practice = r#"{"submission_id":5,"user_id":2,"problem_id":3,"language":"cpp"}"#;
        live.announce_after_submission(in_contest, "board").unwrap();
        live.announce_after_submission(practice, "board").unwrap();
        let published = live.published();
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].contest_id, Some(4));
        assert_eq!(published[0].audience, LiveAudience::Contest);
    }

    #[test]
    fn a_site_publish_names_no_contest() {
        let live = Live::new();
        let admins = LiveAudience::Permission {
            permission: "print:manage".into(),
        };
        live.publish_site("stations", admins.clone()).unwrap();
        let published = live.published();
        assert_eq!(published[0].contest_id, None);
        assert_eq!(published[0].audience, admins);
    }
}

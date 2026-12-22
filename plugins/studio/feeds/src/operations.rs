//! Telling Broccoli how a native tool stands, with its contest's broadcast
//! key: a heartbeat as a broadcast source Operations watches (30 seconds of
//! silence, or of being degraded, alerts), and an issue for each condition
//! the tool meets. A report that fails is logged and dropped: the next beat
//! says the same again.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::json;
use tracing::warn;

/// How long the server has to answer one report. A tool reports between
/// its other work, so a server that hangs costs it this long and no more.
const REPORT_TIMEOUT: Duration = Duration::from_secs(10);

/// Where one tool reports, and under which source name.
#[derive(Clone)]
pub struct Operations {
    client: reqwest::Client,
    /// The contest's broadcast API, such as
    /// `http://10.0.0.2:3000/api/v1/contests/4/broadcast`.
    base: String,
    key: String,
    source: String,
}

impl Operations {
    pub fn new(
        client: reqwest::Client,
        server: &str,
        contest: i32,
        key: &str,
        source: &str,
    ) -> Self {
        Self {
            client,
            base: format!(
                "{}/api/v1/contests/{contest}/broadcast",
                server.trim_end_matches('/')
            ),
            key: key.to_owned(),
            source: source.to_owned(),
        }
    }

    async fn post(&self, what: &str, body: serde_json::Value) {
        match self
            .client
            .post(format!("{}/{what}", self.base))
            .header("X-Broadcast-Key", &self.key)
            .timeout(REPORT_TIMEOUT)
            .json(&body)
            .send()
            .await
        {
            Ok(res) if res.status().is_success() => {}
            Ok(res) => warn!("the server answered {} to the {what} report", res.status()),
            Err(e) => warn!("sending the {what} report: {}", e.without_url()),
        }
    }

    /// The tool is up, as a watched source of `kind` showing `showing`,
    /// `degraded` when it does part of its work only, with data `age` old
    /// (none before its first).
    pub async fn heartbeat(
        &self,
        kind: &str,
        showing: &str,
        degraded: bool,
        age: Option<Duration>,
    ) {
        self.post(
            "heartbeat",
            json!({
                "source": self.source,
                "kind": kind,
                "showing": showing.chars().take(200).collect::<String>(),
                "watched": true,
                "degraded": degraded,
                "data_age_ms": age.map(|age| u64::try_from(age.as_millis()).unwrap_or(u64::MAX)),
                "release": env!("CARGO_PKG_VERSION"),
            }),
        )
        .await;
    }

    /// The tool met `condition`, as `summary` says.
    pub async fn issue(&self, condition: &str, summary: &str) {
        self.post(
            "issues",
            json!({
                "source": self.source,
                "condition": condition,
                "summary": summary.chars().take(300).collect::<String>(),
                "release": env!("CARGO_PKG_VERSION"),
            }),
        )
        .await;
    }
}

/// How long a condition sent to Operations stays raised after it was last
/// seen: one seen again within it is not sent again.
pub const CONDITION_QUIET: Duration = Duration::from_secs(60);

/// The conditions sent to Operations, each with when it was last seen, so
/// a condition is sent once when it starts and again only after it has been
/// quiet for [`CONDITION_QUIET`].
#[derive(Debug, Default)]
pub struct Conditions {
    seen: HashMap<&'static str, Instant>,
}

impl Conditions {
    /// Notes `condition` seen at `now`; true when it is new or had gone
    /// quiet, so it is due to be sent.
    pub fn due(&mut self, condition: &'static str, now: Instant) -> bool {
        match self.seen.insert(condition, now) {
            Some(last) => now.duration_since(last) >= CONDITION_QUIET,
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_condition_is_sent_once_until_it_has_been_quiet_a_minute() {
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        let mut raised = Conditions::default();
        assert!(raised.due("media", at(0)));
        assert!(!raised.due("media", at(30)));
        assert!(!raised.due("media", at(80)), "seen 50 s ago");
        assert!(raised.due("media-restart", at(80)), "each condition apart");
        assert!(raised.due("media", at(140)));
    }

    #[tokio::test]
    async fn a_server_that_never_answers_does_not_hold_the_tool() {
        // Bound and never read from: the kernel takes the connection and
        // nobody answers it. The clock is the test's, so no wait is real.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let ops = Operations::new(reqwest::Client::new(), &server, 4, "key", "tool");
        tokio::time::pause();
        tokio::time::timeout(REPORT_TIMEOUT * 2, ops.issue("media", "down"))
            .await
            .expect("the report gives up on its own");
    }
}

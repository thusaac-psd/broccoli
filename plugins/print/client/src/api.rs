//! Station endpoint client, one per upstream, authed by a PrintStation header.

use std::time::Duration;

use anyhow::{Result, anyhow};
use serde::Deserialize;
use serde_json::json;
use ureq::Agent;

use crate::config::ServerCfg;
use crate::health::PrinterHealth;

const BASE_PATH: &str = "/api/v1/p/print/api/plugins/print";

/// A claimable job, with the fields the station renders and routes by.
#[derive(Debug, Clone, Deserialize)]
pub struct Job {
    pub id: i64,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub problem_label: Option<String>,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub target_printer: Option<String>,
    #[serde(default)]
    pub created_at: Option<f64>,
    /// Where the team sits, so the page reaches the right desk.
    #[serde(default)]
    pub room: Option<String>,
    #[serde(default)]
    pub seat: Option<String>,
    /// The banner the job's contest sets in its Printing settings.
    #[serde(default)]
    pub banner: Option<String>,
}

#[derive(Debug, Deserialize)]
struct JobsResponse {
    #[serde(default)]
    data: Vec<Job>,
}

#[derive(Debug, Deserialize)]
struct HeartbeatResponse {
    station: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimOutcome {
    Claimed,
    Taken,
}

#[derive(Clone)]
pub struct ServerClient {
    agent: Agent,
    base: String,
    auth: String,
    /// The contest whose station list holds the token, sent with every
    /// request so the server checks the token against that list.
    contest: Option<String>,
    pub label: String,
}

impl ServerClient {
    pub fn new(server: &ServerCfg) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .build();
        let base = format!("{}{BASE_PATH}", server.url.trim_end_matches('/'));
        Self {
            agent,
            base,
            auth: format!("PrintStation {}", server.token),
            contest: server.contest.map(|id| id.to_string()),
            label: server.url.clone(),
        }
    }

    /// A request to the station route at `path`, carrying this station's
    /// credential.
    fn request(&self, method: &str, path: &str) -> ureq::Request {
        let req = self
            .agent
            .request(method, &format!("{}{path}", self.base))
            .set("Authorization", &self.auth);
        match &self.contest {
            Some(id) => req.query("contest_id", id),
            None => req,
        }
    }

    /// The server names this station after the credential in `auth`, and
    /// answers with that name.
    pub fn heartbeat(&self, printers: &[PrinterHealth], queue_seen: i64) -> Result<String> {
        let body = json!({
            "printers": printers,
            "version": env!("CARGO_PKG_VERSION"),
            "queue_seen": queue_seen,
        });
        let resp: HeartbeatResponse = self
            .request("POST", "/stations/heartbeat")
            .send_json(body)
            .map_err(status_error)?
            .into_json()?;
        Ok(resp.station)
    }

    pub fn fetch_jobs(&self, limit: usize) -> Result<Vec<Job>> {
        let resp = self
            .request("GET", "/stations/jobs")
            .query("limit", &limit.to_string())
            .call()
            .map_err(status_error)?;
        let parsed: JobsResponse = resp.into_json()?;
        Ok(parsed.data)
    }

    /// A 409 means another station won the claim.
    pub fn claim(&self, id: i64, printer: &str) -> Result<ClaimOutcome> {
        let body = json!({ "printer": printer });
        match self
            .request("POST", &format!("/stations/jobs/{id}/claim"))
            .send_json(body)
        {
            Ok(_) => Ok(ClaimOutcome::Claimed),
            Err(ureq::Error::Status(409, _)) => Ok(ClaimOutcome::Taken),
            Err(e) => Err(status_error(e)),
        }
    }

    /// Report on job `id`, sending again while the server cannot be reached
    /// or answers that it is briefly unavailable. A lost report would leave
    /// the job `printing` after it printed, or held for the claim lease
    /// before it printed, and staff could then print it twice. The server
    /// accepts the same report again from the station holding the job, so a
    /// report that arrived but whose answer was lost is safe to send again.
    pub fn report(
        &self,
        id: i64,
        status: &str,
        pages: Option<u32>,
        error: Option<&str>,
    ) -> Result<()> {
        let body = json!({ "status": status, "pages": pages, "error": error });
        let path = format!("/stations/jobs/{id}/status");
        let mut attempt = 0;
        loop {
            match self.request("POST", &path).send_json(body.clone()) {
                Ok(_) => return Ok(()),
                Err(e) if attempt + 1 < REPORT_ATTEMPTS && retryable(&e) => {
                    std::thread::sleep(report_backoff(attempt));
                    attempt += 1;
                }
                Err(e) => return Err(status_error(e)),
            }
        }
    }
}

/// How many times a report is sent before the station gives up on it.
const REPORT_ATTEMPTS: u32 = 6;

/// The wait before resending a report: 1, 2, 4, 8, 15 s, about half a minute
/// in all, enough to ride out a server restart or a dropped Wi-Fi link.
fn report_backoff(attempt: u32) -> Duration {
    Duration::from_secs((1u64 << attempt.min(4)).min(15))
}

/// Whether a failed request may succeed if sent again: the server was not
/// reached, or it (or a proxy in front of it) was briefly unavailable. A
/// refusal (4xx) is the server's answer and stands.
fn retryable(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::Transport(_) => true,
        ureq::Error::Status(code, _) => matches!(code, 502..=504),
    }
}

/// Surface the server's error message when there is one.
fn status_error(e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::Status(code, resp) => {
            let msg = resp
                .into_json::<serde_json::Value>()
                .ok()
                .and_then(|v| v.get("message")?.as_str().map(String::from))
                .unwrap_or_else(|| format!("HTTP {code}"));
            anyhow!("server returned {code}: {msg}")
        }
        ureq::Error::Transport(t) => anyhow!("connection failed: {t}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_back_off_for_about_half_a_minute() {
        let waits: Vec<u64> = (0..REPORT_ATTEMPTS - 1)
            .map(|a| report_backoff(a).as_secs())
            .collect();
        assert_eq!(waits, [1, 2, 4, 8, 15]);
    }

    #[test]
    fn only_an_unreachable_or_unavailable_server_is_retried() {
        let status = |code| ureq::Error::Status(code, ureq::Response::new(code, "", "").unwrap());
        assert!(retryable(&status(502)));
        assert!(retryable(&status(503)));
        assert!(retryable(&status(504)));
        assert!(!retryable(&status(409)), "a refusal stands");
        assert!(!retryable(&status(403)));
        assert!(!retryable(&status(500)), "a server error is not transient");
    }
}

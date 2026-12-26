//! Station endpoint client, one per upstream, authed by a PrintStation header.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use ureq::Agent;

use crate::config::ServerCfg;
use crate::health::PrinterHealth;
use crate::pacing::Claim;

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

/// A claim as the heartbeat lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Holding {
    pub job_id: i64,
    pub claim_id: String,
}

/// The server's answer to a check-in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Beat {
    /// The name the server knows this station by.
    pub station: String,
    /// The held jobs whose claim is no longer current: canceled, sent again
    /// by staff, or taken over. They must not print, and nothing is reported
    /// about them.
    pub void: Vec<i64>,
}

#[derive(Debug, Deserialize)]
struct ClaimResponse {
    claim_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimOutcome {
    /// The job is this station's, under this claim id.
    Claimed(String),
    Taken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Printing,
    Done,
    Failed,
    /// Back in the queue unprinted, for another printer.
    Returned,
}

/// What the station says about a job it claimed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub claim: Claim,
    pub status: Status,
    #[serde(default)]
    pub pages: Option<u32>,
    /// Why, for staff.
    #[serde(default)]
    pub error: Option<String>,
    /// A failed job may be on paper, or may still come.
    #[serde(default)]
    pub may_be_printed: bool,
}

/// Why a request failed, by what the station does about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The server was not reached, so asking it anything more is no use now.
    Unreachable(String),
    /// The server answered that the job is not this claim's: 409.
    Conflict(String),
    /// The server will not take this request however often it is sent.
    Rejected(String),
    /// The server failed, or does not accept the station's token now. The
    /// same request may succeed later.
    Refused(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(m) | Self::Conflict(m) | Self::Rejected(m) | Self::Refused(m) => {
                f.write_str(m)
            }
        }
    }
}

type Result<T> = std::result::Result<T, Failure>;

/// The server as the station uses it.
pub trait Upstream: Send + Sync {
    /// Checks in with each printer's health and the claims the station holds.
    fn heartbeat(&self, printers: &[PrinterHealth], holding: &[Holding]) -> Result<Beat>;
    /// The jobs `printers` may take, oldest first: at most `limit` that any
    /// printer may take and `limit` pinned to each.
    fn fetch_jobs(&self, printers: &[&str], limit: usize) -> Result<Vec<Job>>;
    fn claim(&self, job_id: i64, printer: &str) -> Result<ClaimOutcome>;
    /// One attempt. The server takes the same report again under the same
    /// claim, so one whose answer was lost is safe to send again.
    fn report(&self, report: &Report) -> Result<()>;
}

#[derive(Clone)]
pub struct ServerClient {
    agent: Agent,
    base: String,
    auth: String,
    /// The contest whose station list holds the token, sent with every
    /// request so the server checks the token against that list.
    contest: Option<String>,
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
}

impl Upstream for ServerClient {
    fn heartbeat(&self, printers: &[PrinterHealth], holding: &[Holding]) -> Result<Beat> {
        let body = json!({
            "printers": printers,
            "version": env!("CARGO_PKG_VERSION"),
            "holding": holding,
        });
        self.request("POST", "/stations/heartbeat")
            .send_json(body)
            .map_err(failure)?
            .into_json()
            .map_err(lost_answer)
    }

    fn fetch_jobs(&self, printers: &[&str], limit: usize) -> Result<Vec<Job>> {
        let resp = self
            .request("GET", "/stations/jobs")
            .query("printers", &json!(printers).to_string())
            .query("limit", &limit.to_string())
            .call()
            .map_err(failure)?;
        let parsed: JobsResponse = resp.into_json().map_err(lost_answer)?;
        Ok(parsed.data)
    }

    fn claim(&self, job_id: i64, printer: &str) -> Result<ClaimOutcome> {
        let answer = self
            .request("POST", &format!("/stations/jobs/{job_id}/claim"))
            .send_json(json!({ "printer": printer }))
            .map_err(failure);
        match answer {
            Ok(resp) => {
                let claimed: ClaimResponse = resp.into_json().map_err(lost_answer)?;
                Ok(ClaimOutcome::Claimed(claimed.claim_id))
            }
            Err(Failure::Conflict(_)) => Ok(ClaimOutcome::Taken),
            Err(e) => Err(e),
        }
    }

    fn report(&self, report: &Report) -> Result<()> {
        let body = json!({
            "claim_id": report.claim.claim_id,
            "status": report.status,
            "pages": report.pages,
            "error": report.error,
            "may_be_printed": report.may_be_printed,
        });
        self.request(
            "POST",
            &format!("/stations/jobs/{}/status", report.claim.job_id),
        )
        .send_json(body)
        .map(drop)
        .map_err(failure)
    }
}

/// An answer that broke off on its way: the server may have done as asked.
fn lost_answer(e: std::io::Error) -> Failure {
    Failure::Unreachable(format!("answer not read: {e}"))
}

/// What a failed request means, with the server's own message when it has one.
fn failure(e: ureq::Error) -> Failure {
    match e {
        ureq::Error::Status(code, resp) => {
            let msg = resp
                .into_json::<serde_json::Value>()
                .ok()
                .and_then(|v| v.get("message")?.as_str().map(String::from))
                .unwrap_or_else(|| format!("HTTP {code}"));
            let msg = format!("server returned {code}: {msg}");
            match code {
                409 => Failure::Conflict(msg),
                400 | 404 | 413 | 422 => Failure::Rejected(msg),
                // A proxy in front of a server that is not running.
                502..=504 => Failure::Unreachable(msg),
                _ => Failure::Refused(msg),
            }
        }
        ureq::Error::Transport(t) => Failure::Unreachable(format!("connection failed: {t}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_servers_final_answers_end_a_request() {
        let of = |code| {
            failure(ureq::Error::Status(
                code,
                ureq::Response::new(code, "", "").unwrap(),
            ))
        };
        assert!(matches!(of(502), Failure::Unreachable(_)));
        assert!(matches!(of(504), Failure::Unreachable(_)));
        assert!(matches!(of(409), Failure::Conflict(_)));
        assert!(matches!(of(400), Failure::Rejected(_)));
        assert!(matches!(of(403), Failure::Refused(_)), "a token can return");
        assert!(matches!(of(500), Failure::Refused(_)));
    }
}

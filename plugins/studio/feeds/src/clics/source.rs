//! Reading a contest from the server as the overlays do: the host's contest,
//! and the contest plugin's board and run feeds, over HTTP with a broadcast
//! key, or as a signed-in staff member, who sees through the freeze. Every
//! run is read once by paging the run feed (`after`), then kept
//! up to date from the latest runs and new pages, with the whole feed read
//! again now and then and whenever the board starts or stops holding
//! results back, when many runs change at once.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use broccoli_cli_core::api::contest::ContestResponse;
use broccoli_cli_core::client::Client;
use broccoli_cli_core::session::SessionError;
use broccoli_server_sdk::board_feed::BoardFeed;
use broccoli_server_sdk::run_feed::{FeedRun, RunFeed};
use chrono::DateTime;
use reqwest::header::DATE;
use serde::de::DeserializeOwned;

use super::model::{HostContest, Reading};

/// How often every run is read again, so a result that changed without a
/// newer run (a rejudge) reaches the export.
pub const SWEEP_EVERY: Duration = Duration::from_secs(30);

/// How the bridge reads: what it sends with each request.
#[derive(Clone)]
pub enum Reader {
    /// A broadcast key: what goes on air, the frozen view.
    Key(String),
    /// A staff member's own session, kept by the bridge (`clics login`):
    /// the board as staff see it, the full view. The session refreshes
    /// itself as it is used, for as long as its refresh token lasts.
    Staff(Arc<Client>),
}

/// The staff session ended: the server refused to refresh it, so only a new
/// sign-in reads the full view again.
#[derive(Debug)]
pub struct SignedOut;

impl std::fmt::Display for SignedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the staff sign-in has ended")
    }
}

impl std::error::Error for SignedOut {}

/// The account signed in sees the board as a spectator does: frozen, or
/// not whole. It is not staff of the contest, so it reads no full view.
#[derive(Debug)]
pub struct NotStaff;

impl std::fmt::Display for NotStaff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the account signed in does not see the whole board")
    }
}

impl std::error::Error for NotStaff {}

/// The server refused the broadcast key: it is revoked, or not one of this
/// contest's. No retry reads with it again.
#[derive(Debug)]
pub struct KeyRefused(pub String);

impl std::fmt::Display for KeyRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the server refused the broadcast key: {}", self.0)
    }
}

impl std::error::Error for KeyRefused {}

/// Why a reading without the server's own time is of no use.
const NO_DATE: &str = "the server sent no Date header to time the reading by";

/// The server answered 403 to what the address serves.
#[derive(Debug)]
struct Forbidden {
    answer: String,
    /// The server's clock, from its `Date` header.
    at_ms: Option<i64>,
}

impl std::fmt::Display for Forbidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.answer)
    }
}

impl std::error::Error for Forbidden {}

/// The contest keeps its board or its runs from the public, so a key reads
/// neither: the contest's own setting, and no fault of the reader's.
#[derive(Debug)]
pub struct FeedHidden {
    answer: String,
    /// When it answered so, on the server's clock.
    pub at_ms: i64,
}

impl std::fmt::Display for FeedHidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the contest hides its standings or runs from the public: {}",
            self.answer
        )
    }
}

impl std::error::Error for FeedHidden {}

/// A session's answer as a read's error: [`SignedOut`] when it ended.
fn session_error(e: SessionError) -> anyhow::Error {
    match e {
        SessionError::Rejected => anyhow!(SignedOut),
        other => anyhow!("the staff session: {other}"),
    }
}

impl Reader {
    /// `request` with this reader's credential, and the bearer token it
    /// carries, if any.
    fn sign(
        &self,
        request: reqwest::RequestBuilder,
    ) -> anyhow::Result<(reqwest::RequestBuilder, Option<String>)> {
        Ok(match self {
            Self::Key(key) => (request.header("X-Broadcast-Key", key), None),
            Self::Staff(client) => {
                let token = client.session().bearer().map_err(session_error)?;
                (request.bearer_auth(&token), Some(token))
            }
        })
    }

    /// After the server refused `token`: refresh the staff session, off the
    /// async threads (the session's client blocks).
    async fn renew(&self, token: String) -> anyhow::Result<()> {
        let Self::Staff(client) = self else {
            return Ok(());
        };
        let client = client.clone();
        tokio::task::spawn_blocking(move || client.renew(&token))
            .await
            .context("refreshing the staff session")?
            .map_err(session_error)
    }
}

/// One contest on one server, read again and again.
pub struct Source {
    client: reqwest::Client,
    /// The server's API, such as `http://10.0.0.2:3000/api/v1`.
    api: String,
    contest_id: i32,
    reader: Reader,
    runs: BTreeMap<i32, FeedRun>,
    swept_at: Option<Instant>,
    held_back: Option<bool>,
}

impl Source {
    pub fn new(client: reqwest::Client, server: &str, contest_id: i32, reader: Reader) -> Self {
        Self {
            client,
            api: format!("{}/api/v1", server.trim_end_matches('/')),
            contest_id,
            reader,
            runs: BTreeMap::new(),
            swept_at: None,
            held_back: None,
        }
    }

    /// GETs `url` as JSON, with the server's clock from its `Date` header.
    /// A staff session the server refuses is refreshed and the read sent
    /// again once.
    async fn get<T: DeserializeOwned>(&self, url: &str) -> anyhow::Result<(T, Option<i64>)> {
        let (request, token) = self.reader.sign(self.client.get(url))?;
        let mut response = request
            .send()
            .await
            .with_context(|| format!("reaching {url}"))?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED
            && let Some(token) = token
        {
            self.reader.renew(token).await?;
            let (request, _) = self.reader.sign(self.client.get(url))?;
            response = request
                .send()
                .await
                .with_context(|| format!("reaching {url}"))?;
        }
        let status = response.status();
        let at = response
            .headers()
            .get(DATE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| DateTime::parse_from_rfc2822(v).ok())
            .map(|t| t.timestamp_millis());
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            if status == reqwest::StatusCode::UNAUTHORIZED && matches!(self.reader, Reader::Key(_))
            {
                bail!(KeyRefused(body.chars().take(300).collect()));
            }
            let answer = format!(
                "{url} answered {status}: {}",
                body.chars().take(300).collect::<String>()
            );
            if status == reqwest::StatusCode::FORBIDDEN {
                bail!(Forbidden { answer, at_ms: at });
            }
            bail!(answer);
        }
        let value = response
            .json()
            .await
            .with_context(|| format!("reading {url}"))?;
        Ok((value, at))
    }

    /// GETs `path` of the contest plugin's feeds: [`FeedHidden`] when a key
    /// may not read it.
    async fn feed<T: DeserializeOwned>(
        &self,
        contest_type: &str,
        path: &str,
    ) -> anyhow::Result<(T, Option<i64>)> {
        let url = format!(
            "{}/p/{contest_type}/api/plugins/{contest_type}/contests/{}/{path}",
            self.api, self.contest_id
        );
        self.get(&url)
            .await
            .map_err(|e| match (e.downcast_ref::<Forbidden>(), &self.reader) {
                (Some(Forbidden { answer, at_ms }), Reader::Key(_)) => match at_ms {
                    Some(at_ms) => anyhow!(FeedHidden {
                        answer: answer.clone(),
                        at_ms: *at_ms,
                    }),
                    None => anyhow!(NO_DATE),
                },
                _ => e,
            })
    }

    /// Every run after `after`, page by page.
    async fn pages(&self, contest_type: &str, mut after: i32) -> anyhow::Result<Vec<FeedRun>> {
        let mut runs = Vec::new();
        loop {
            let (page, _): (RunFeed, _) = self
                .feed(contest_type, &format!("runs?after={after}"))
                .await?;
            let Some(last) = page.runs.last().map(|r| r.id) else {
                break;
            };
            let more = page.more;
            runs.extend(page.runs);
            if !more || last <= after {
                break;
            }
            after = last;
        }
        Ok(runs)
    }

    /// Reads the contest once. The board is read first, so every run it
    /// counts is in the runs read after it.
    pub async fn read(&mut self, now: Instant) -> anyhow::Result<Reading> {
        // Staff read the contest itself; a key reads what spectators see.
        let url = match self.reader {
            Reader::Key(_) => format!("{}/contests/{}/spectate", self.api, self.contest_id),
            Reader::Staff(_) => format!("{}/contests/{}", self.api, self.contest_id),
        };
        let (contest, _): (ContestResponse, _) = self.get(&url).await?;
        let contest = HostContest::from_response(&contest)?;
        let (board, at): (BoardFeed, _) = self.feed(&contest.contest_type, "board").await?;
        // Staff see the whole board through the freeze; an account that
        // does not is not staff, and its reads go no further.
        if matches!(self.reader, Reader::Staff(_)) && (board.held_back || !board.full) {
            bail!(NotStaff);
        }
        let at_ms = at.context(NO_DATE)?;
        // Before the start, by the server's own clock, there are no runs and
        // a key's run feed is hidden: the reading has none, so a reader
        // keeps going (the director posts its empty list) instead of
        // failing until the start.
        if contest.contest_ms(at_ms) < 0 {
            self.runs.clear();
            self.swept_at = None;
            return Ok(Reading {
                contest,
                board,
                runs: Vec::new(),
                at_ms,
            });
        }
        let sweep = self
            .swept_at
            .is_none_or(|t| now.duration_since(t) >= SWEEP_EVERY)
            || self.held_back != Some(board.held_back);
        if sweep {
            let all = self.pages(&contest.contest_type, 0).await?;
            self.runs = all.into_iter().map(|r| (r.id, r)).collect();
            self.swept_at = Some(now);
        } else {
            let (latest, _): (RunFeed, _) = self.feed(&contest.contest_type, "runs").await?;
            let after = self.runs.keys().next_back().copied().unwrap_or(0);
            let new = self.pages(&contest.contest_type, after).await?;
            for run in latest.runs.into_iter().chain(new) {
                self.runs.insert(run.id, run);
            }
        }
        self.held_back = Some(board.held_back);
        Ok(Reading {
            contest,
            board,
            runs: self.runs.values().cloned().collect(),
            at_ms,
        })
    }
}

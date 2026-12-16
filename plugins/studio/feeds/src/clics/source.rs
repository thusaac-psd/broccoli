//! Reading a contest from the server as the overlays do: the host's contest,
//! and the contest plugin's board and run feeds, over HTTP with a broadcast
//! key. Every run is read once by paging the run feed (`after`), then kept
//! up to date from the latest runs and new pages, with the whole feed read
//! again now and then and whenever the board starts or stops holding
//! results back, when many runs change at once.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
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
}

impl Reader {
    fn sign(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self {
            Self::Key(key) => request.header("X-Broadcast-Key", key),
        }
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
    async fn get<T: DeserializeOwned>(&self, url: &str) -> anyhow::Result<(T, Option<i64>)> {
        let response = self
            .reader
            .sign(self.client.get(url))
            .send()
            .await
            .with_context(|| format!("reaching {url}"))?;
        let status = response.status();
        let at = response
            .headers()
            .get(DATE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| DateTime::parse_from_rfc2822(v).ok())
            .map(|t| t.timestamp_millis());
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            bail!(
                "{url} answered {status}: {}",
                body.chars().take(300).collect::<String>()
            );
        }
        let value = response
            .json()
            .await
            .with_context(|| format!("reading {url}"))?;
        Ok((value, at))
    }

    fn plugin(&self, contest_type: &str, path: &str) -> String {
        format!(
            "{}/p/{contest_type}/api/plugins/{contest_type}/contests/{}/{path}",
            self.api, self.contest_id
        )
    }

    /// Every run after `after`, page by page.
    async fn pages(&self, contest_type: &str, mut after: i32) -> anyhow::Result<Vec<FeedRun>> {
        let mut runs = Vec::new();
        loop {
            let url = self.plugin(contest_type, &format!("runs?after={after}"));
            let (page, _): (RunFeed, _) = self.get(&url).await?;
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
        let url = format!("{}/contests/{}/spectate", self.api, self.contest_id);
        let (contest, _): (HostContest, _) = self.get(&url).await?;
        let (board, at): (BoardFeed, _) = self
            .get(&self.plugin(&contest.contest_type, "board"))
            .await?;
        let at_ms = at.context("the server sent no Date header to time the reading by")?;
        let sweep = self
            .swept_at
            .is_none_or(|t| now.duration_since(t) >= SWEEP_EVERY)
            || self.held_back != Some(board.held_back);
        if sweep {
            let all = self.pages(&contest.contest_type, 0).await?;
            self.runs = all.into_iter().map(|r| (r.id, r)).collect();
            self.swept_at = Some(now);
        } else {
            let (latest, _): (RunFeed, _) = self
                .get(&self.plugin(&contest.contest_type, "runs"))
                .await?;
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

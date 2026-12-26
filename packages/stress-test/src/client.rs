use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use reqwest::{StatusCode, multipart};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::dto::{
    AddContestProblemRequest, AssignSeatsRequest, AssignSeatsResponse, BulkAddParticipantsRequest,
    BulkAddParticipantsResponse, ContestProblemResponse, ContestResponse, CreateContestRequest,
    CreateProblemRequest, CreateSubmissionRequest, CreateTestCaseRequest, ErrorBody, LoginRequest,
    LoginResponse, ProblemResponse, RegistriesResponse, RunCodeRequest, SubmissionResponse,
    TestCaseListItem, TestCaseListResponse, TestCaseResponse,
};
use crate::dto::{ClarificationResponse, CreateClarificationRequest, SubmissionStatus, Withheld};
use crate::error::{StressError, StressResult};

/// How often the `wait_for_*` helpers re-fetch a pending submission or code run.
pub const TERMINAL_POLL_INTERVAL: Duration = Duration::from_millis(200);

/// How often a pending submission is polled, while it is judged and while a
/// plugin outage withholds its outcome.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub judging: Duration,
    pub outage: Duration,
}

impl Pace {
    /// The pace of the run's own checks: [`TERMINAL_POLL_INTERVAL`] throughout.
    pub const CHECK: Pace = Pace {
        judging: TERMINAL_POLL_INTERVAL,
        outage: TERMINAL_POLL_INTERVAL,
    };

    /// The web app's pace on a contestant's open submission (the web SDK's
    /// `JUDGING_POLL_MS` and `PLUGIN_OUTAGE_POLL_MS`), so a modeled contestant
    /// asks the server as often as a real one.
    pub const CONTESTANT: Pace = Pace {
        judging: Duration::from_secs(1),
        outage: Duration::from_secs(30),
    };
}

/// How many times a request the server answers busy (503, with
/// `Retry-After`) is sent again, as the web app retries a busy query.
pub const BUSY_RETRIES: u32 = 6;

/// The wait before resending a busy request whose answer names none.
const BUSY_WAIT: Duration = Duration::from_secs(1);

/// The server's back-pressure the clients sharing it met: every busy answer
/// a request was resent after, and every poll that found a submission's
/// outcome withheld because a plugin could not decide on it.
#[derive(Debug, Default)]
pub struct Meter {
    pub busy_retries: AtomicU64,
    pub outage_polls: AtomicU64,
}

impl Meter {
    pub fn busy_retries(&self) -> u64 {
        self.busy_retries.load(Ordering::Relaxed)
    }

    pub fn outage_polls(&self) -> u64 {
        self.outage_polls.load(Ordering::Relaxed)
    }
}

/// What one poll of a pending resource read.
enum Polled {
    Status(SubmissionStatus),
    /// Withheld while a plugin cannot decide on it: the poll goes on.
    Outage(String),
    /// Withheld from this client for good, or for longer than a run waits.
    Withheld,
}

#[derive(Debug, Clone)]
pub enum AuthCreds {
    Token(String),
    UsernamePassword { username: String, password: String },
}

#[derive(Debug)]
struct Inner {
    http: reqwest::Client,
    base_url: String,
    creds: AuthCreds,
    token: RwLock<String>,
    /// The refresh cookie the latest sign-in or refresh set, as a browser
    /// keeps it.
    refresh_cookie: std::sync::Mutex<Option<String>>,
    /// Held while the access token is renewed, so requests that meet one
    /// expired token renew it once.
    renewing: tokio::sync::Mutex<()>,
    /// When the access token is renewed next, ahead of its expiry, as the
    /// web app renews it.
    renew_at: std::sync::Mutex<Option<Instant>>,
    run_id: String,
    request_seq: AtomicU64,
    meter: Arc<Meter>,
}

#[derive(Debug, Clone)]
pub struct Client(Arc<Inner>);

impl Client {
    pub async fn new(base_url: String, creds: AuthCreds) -> StressResult<Self> {
        Self::new_with_run_id(base_url, creds, format!("stress-{}", Uuid::now_v7())).await
    }

    pub async fn new_with_run_id(
        base_url: String,
        creds: AuthCreds,
        run_id: String,
    ) -> StressResult<Self> {
        Self::new_with_meter(base_url, creds, run_id, Arc::default()).await
    }

    /// A client counting the back-pressure it meets into `meter`, which
    /// other clients may share.
    pub async fn new_with_meter(
        base_url: String,
        creds: AuthCreds,
        run_id: String,
        meter: Arc<Meter>,
    ) -> StressResult<Self> {
        let http = reqwest::Client::builder()
            .build()
            .map_err(StressError::Network)?;

        let initial_token = match &creds {
            AuthCreds::Token(t) => t.clone(),
            AuthCreds::UsernamePassword { .. } => String::new(),
        };

        let client = Client(Arc::new(Inner {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            creds: creds.clone(),
            token: RwLock::new(initial_token),
            refresh_cookie: std::sync::Mutex::new(None),
            renewing: tokio::sync::Mutex::new(()),
            renew_at: std::sync::Mutex::new(None),
            run_id,
            request_seq: AtomicU64::new(0),
            meter,
        }));

        if matches!(client.0.creds, AuthCreds::UsernamePassword { .. }) {
            client.login().await?;
        }

        Ok(client)
    }

    pub fn run_id(&self) -> &str {
        &self.0.run_id
    }

    pub fn base_url(&self) -> &str {
        &self.0.base_url
    }

    pub fn meter(&self) -> &Arc<Meter> {
        &self.0.meter
    }

    pub fn supports_login_probe(&self) -> bool {
        matches!(self.0.creds, AuthCreds::UsernamePassword { .. })
    }

    fn next_request_id(&self) -> String {
        let next = self.0.request_seq.fetch_add(1, Ordering::Relaxed) + 1;
        format!("{}-{}", self.0.run_id, next)
    }

    fn instrument_request(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        request
            .header("x-broccoli-stress-run-id", self.0.run_id.as_str())
            .header("x-request-id", self.next_request_id())
    }

    pub async fn login(&self) -> StressResult<()> {
        let (username, password) = match &self.0.creds {
            AuthCreds::UsernamePassword { username, password } => {
                (username.clone(), password.clone())
            }
            AuthCreds::Token(_) => {
                return Err(StressError::Auth(
                    "client built with a static token cannot re-login".into(),
                ));
            }
        };

        let url = format!("{}/api/v1/auth/login", self.0.base_url);
        let body = LoginRequest { username, password };

        let resp = self
            .instrument_request(self.0.http.post(&url))
            .json(&body)
            .send()
            .await
            .map_err(StressError::Network)?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(StressError::Auth(format!(
                "login returned {}: {}",
                status.as_u16(),
                text
            )));
        }

        self.signed_in(resp, "login").await
    }

    /// Stores the access token a sign-in or refresh answered, and the
    /// refresh cookie it set.
    async fn signed_in(&self, resp: reqwest::Response, what: &str) -> StressResult<()> {
        if let Some(cookie) = refresh_cookie(&resp) {
            *self
                .0
                .refresh_cookie
                .lock()
                .expect("the refresh cookie's lock is not poisoned") = Some(cookie);
        }
        let parsed: LoginResponse = resp
            .json()
            .await
            .map_err(|e| StressError::Decode(format!("{what} response: {e}")))?;
        // At nine tenths of its life, as the web app renews it, so no
        // request meets the token expired. Written before the token, so a
        // request that sees the new token never sees the old renewal time.
        let life = Duration::from_millis(u64::try_from(parsed.expires_in).unwrap_or(0) * 900);
        self.renew_after(life);
        *self.0.token.write().await = parsed.token;
        Ok(())
    }

    fn renew_after(&self, wait: Duration) {
        *self
            .0
            .renew_at
            .lock()
            .expect("the renewal time's lock is not poisoned") = Some(Instant::now() + wait);
    }

    /// The token to send a request with, renewed first when its renewal
    /// is due.
    async fn token_for_request(&self) -> StressResult<String> {
        let due = self
            .0
            .renew_at
            .lock()
            .expect("the renewal time's lock is not poisoned")
            .is_some_and(|at| Instant::now() >= at);
        let token = self.token_snapshot().await;
        if due && self.can_relogin() {
            // The token still has a tenth of its life: a renewal that fails
            // sends it anyway, and the next try waits a moment, as the web
            // app's does. A 401 still renews it.
            if let Err(error) = self.renew(&token).await {
                tracing::warn!(%error, "Could not renew the access token ahead of its expiry");
                self.renew_after(RENEW_RETRY);
            }
            return Ok(self.token_snapshot().await);
        }
        Ok(token)
    }

    /// Renews the access token `stale` when its renewal is due or after the
    /// server refused it, as the web app does: with the refresh cookie, and by signing in again only
    /// when there is no cookie or the server refuses it (the session ended).
    /// A request that met the same token while another renewed it finds the
    /// token already renewed and sends nothing.
    pub(crate) async fn renew(&self, stale: &str) -> StressResult<()> {
        let _renewing = self.0.renewing.lock().await;
        if self.token_snapshot().await != stale {
            return Ok(());
        }
        let cookie = self
            .0
            .refresh_cookie
            .lock()
            .expect("the refresh cookie's lock is not poisoned")
            .clone();
        if let Some(cookie) = cookie {
            let url = format!("{}/api/v1/auth/refresh", self.0.base_url);
            let resp = self
                .instrument_request(self.0.http.post(&url))
                .header(
                    reqwest::header::COOKIE,
                    format!("{REFRESH_COOKIE}={cookie}"),
                )
                .send()
                .await
                .map_err(StressError::Network)?;
            match resp.status() {
                status if status.is_success() => return self.signed_in(resp, "refresh").await,
                StatusCode::UNAUTHORIZED => {}
                _ => return Err(drain_error(resp).await),
            }
        }
        self.login().await
    }

    pub async fn list_registries(&self) -> StressResult<RegistriesResponse> {
        let url = format!("{}/api/v1/plugins/registries", self.0.base_url);
        let resp = self.instrument_request(self.0.http.get(url)).send().await?;
        if !resp.status().is_success() {
            return Err(drain_error(resp).await);
        }
        decode_json(resp).await
    }

    pub async fn create_problem(
        &self,
        req: &CreateProblemRequest,
    ) -> StressResult<ProblemResponse> {
        self.send_json_with_retry(reqwest::Method::POST, "/api/v1/problems", Some(req))
            .await
    }

    pub async fn get_problem(&self, id: i32) -> StressResult<ProblemResponse> {
        self.send_json_with_retry::<(), _>(
            reqwest::Method::GET,
            &format!("/api/v1/problems/{}", id),
            None,
        )
        .await
    }

    pub async fn delete_problem(&self, problem_id: i32) -> StressResult<()> {
        self.send_unit_with_retry::<()>(
            reqwest::Method::DELETE,
            &format!("/api/v1/problems/{}", problem_id),
            None,
        )
        .await
    }

    pub async fn create_test_case(
        &self,
        problem_id: i32,
        req: &CreateTestCaseRequest,
    ) -> StressResult<TestCaseResponse> {
        self.send_json_with_retry(
            reqwest::Method::POST,
            &format!("/api/v1/problems/{}/test-cases", problem_id),
            Some(req),
        )
        .await
    }

    pub async fn create_submission(
        &self,
        problem_id: i32,
        req: &CreateSubmissionRequest,
    ) -> StressResult<SubmissionResponse> {
        self.send_json_with_retry(
            reqwest::Method::POST,
            &format!("/api/v1/problems/{}/submissions", problem_id),
            Some(req),
        )
        .await
    }

    pub async fn create_contest_submission(
        &self,
        contest_id: i32,
        problem_id: i32,
        req: &CreateSubmissionRequest,
    ) -> StressResult<SubmissionResponse> {
        self.send_json_with_retry(
            reqwest::Method::POST,
            &format!(
                "/api/v1/contests/{}/problems/{}/submissions",
                contest_id, problem_id,
            ),
            Some(req),
        )
        .await
    }

    /// The server's clock now, from the `Date` header of `GET /livez`, which
    /// the server stamps from the platform clock: times a run gives the
    /// server hold there whatever this host's clock says.
    pub async fn server_now(&self) -> StressResult<chrono::DateTime<chrono::Utc>> {
        let url = format!("{}/livez", self.0.base_url);
        let resp = self
            .instrument_request(self.0.http.get(url))
            .send()
            .await
            .map_err(StressError::Network)?;
        let date = resp
            .headers()
            .get(reqwest::header::DATE)
            .and_then(|d| d.to_str().ok())
            .ok_or_else(|| StressError::Decode("the server's answer has no Date header".into()))?;
        chrono::DateTime::parse_from_rfc2822(date)
            .map(|d| d.with_timezone(&chrono::Utc))
            .map_err(|e| StressError::Decode(format!("the server's Date header {date:?}: {e}")))
    }

    pub async fn create_contest(
        &self,
        req: &CreateContestRequest,
    ) -> StressResult<ContestResponse> {
        self.send_json_with_retry(reqwest::Method::POST, "/api/v1/contests", Some(req))
            .await
    }

    pub async fn add_problem_to_contest(
        &self,
        contest_id: i32,
        req: &AddContestProblemRequest,
    ) -> StressResult<ContestProblemResponse> {
        self.send_json_with_retry(
            reqwest::Method::POST,
            &format!("/api/v1/contests/{}/problems", contest_id),
            Some(req),
        )
        .await
    }

    pub async fn delete_contest(&self, contest_id: i32) -> StressResult<()> {
        self.send_unit_with_retry::<()>(
            reqwest::Method::DELETE,
            &format!("/api/v1/contests/{}", contest_id),
            None,
        )
        .await
    }

    /// Sets enrolled contestants' rooms, seats and team details.
    pub async fn assign_seats(
        &self,
        contest_id: i32,
        req: &AssignSeatsRequest,
    ) -> StressResult<AssignSeatsResponse> {
        self.send_json_with_retry(
            reqwest::Method::PUT,
            &format!("/api/v1/contests/{}/participants/seats", contest_id),
            Some(req),
        )
        .await
    }

    pub async fn bulk_add_participants(
        &self,
        contest_id: i32,
        req: &BulkAddParticipantsRequest,
    ) -> StressResult<BulkAddParticipantsResponse> {
        self.send_json_with_retry(
            reqwest::Method::POST,
            &format!("/api/v1/contests/{}/participants/bulk", contest_id),
            Some(req),
        )
        .await
    }

    pub async fn get_submission(&self, id: i32) -> StressResult<SubmissionResponse> {
        self.send_json_with_retry::<(), _>(
            reqwest::Method::GET,
            &format!("/api/v1/submissions/{}", id),
            None,
        )
        .await
    }

    pub async fn get_dlq_stats(&self) -> StressResult<crate::dto::DlqStatsResponse> {
        self.send_json_with_retry::<(), _>(reqwest::Method::GET, "/api/v1/dlq/stats", None)
            .await
    }

    pub async fn list_contest_problems(
        &self,
        contest_id: i32,
    ) -> StressResult<Vec<ContestProblemResponse>> {
        self.send_json_with_retry::<(), _>(
            reqwest::Method::GET,
            &format!("/api/v1/contests/{}/problems", contest_id),
            None,
        )
        .await
    }

    pub async fn get_contest(&self, contest_id: i32) -> StressResult<ContestResponse> {
        self.send_json_with_retry::<(), _>(
            reqwest::Method::GET,
            &format!("/api/v1/contests/{}", contest_id),
            None,
        )
        .await
    }

    /// Posts a clarification to contest `contest_id` and returns its id.
    pub async fn create_clarification(
        &self,
        contest_id: i32,
        request: &CreateClarificationRequest,
    ) -> StressResult<i32> {
        let created: ClarificationResponse = self
            .send_json_with_retry(
                reqwest::Method::POST,
                &format!("/api/v1/contests/{contest_id}/clarifications"),
                Some(request),
            )
            .await?;
        Ok(created.id)
    }

    /// Answers clarification `clarification_id` of contest `contest_id`,
    /// for every contestant when `is_public`.
    pub async fn reply_clarification(
        &self,
        contest_id: i32,
        clarification_id: i32,
        content: &str,
        is_public: bool,
    ) -> StressResult<()> {
        self.send_unit_with_retry(
            reqwest::Method::POST,
            &format!("/api/v1/contests/{contest_id}/clarifications/{clarification_id}/reply"),
            Some(&serde_json::json!({ "content": content, "is_public": is_public })),
        )
        .await
    }

    /// Every test case of the problem, a page at a time.
    pub async fn list_test_cases(&self, problem_id: i32) -> StressResult<Vec<TestCaseListItem>> {
        let mut all = Vec::new();
        for page in 1.. {
            let res: TestCaseListResponse = self
                .send_json_with_retry::<(), _>(
                    reqwest::Method::GET,
                    &format!("/api/v1/problems/{problem_id}/test-cases?page={page}&per_page=100"),
                    None,
                )
                .await?;
            all.extend(res.data);
            if page >= res.pagination.total_pages {
                break;
            }
        }
        Ok(all)
    }

    pub async fn get_test_case(
        &self,
        problem_id: i32,
        tc_id: i32,
    ) -> StressResult<TestCaseResponse> {
        self.send_json_with_retry::<(), _>(
            reqwest::Method::GET,
            &format!("/api/v1/problems/{}/test-cases/{}", problem_id, tc_id),
            None,
        )
        .await
    }

    pub async fn list_attachments(
        &self,
        problem_id: i32,
    ) -> StressResult<crate::dto::AttachmentListResponse> {
        self.send_json_with_retry::<(), _>(
            reqwest::Method::GET,
            &format!("/api/v1/problems/{}/attachments", problem_id),
            None,
        )
        .await
    }

    pub async fn download_attachment(
        &self,
        problem_id: i32,
        ref_id: &str,
    ) -> StressResult<Vec<u8>> {
        self.send_bytes_with_retry::<()>(
            reqwest::Method::GET,
            &format!("/api/v1/problems/{}/attachments/{}", problem_id, ref_id),
            None,
        )
        .await
    }

    pub async fn run_contest_code(
        &self,
        contest_id: i32,
        problem_id: i32,
        req: &RunCodeRequest,
    ) -> StressResult<crate::dto::CodeRunResponse> {
        self.send_json_with_retry(
            reqwest::Method::POST,
            &format!(
                "/api/v1/contests/{}/problems/{}/code-runs",
                contest_id, problem_id,
            ),
            Some(req),
        )
        .await
    }

    pub async fn get_code_run(&self, id: i32) -> StressResult<crate::dto::CodeRunResponse> {
        self.send_json_with_retry::<(), _>(
            reqwest::Method::GET,
            &format!("/api/v1/code-runs/{}", id),
            None,
        )
        .await
    }

    /// Poll a submission until it reaches a terminal status, and return it
    /// with that status. A submission whose outcome a plugin cannot decide on
    /// right now is polled on; one withheld from this client otherwise never
    /// shows a status, so it fails at once.
    pub async fn wait_for_submission(
        &self,
        id: i32,
        timeout: Duration,
    ) -> StressResult<(SubmissionStatus, SubmissionResponse)> {
        self.wait_for_submission_at(id, timeout, Pace::CHECK).await
    }

    /// [`Self::wait_for_submission`], polling at `pace`.
    pub async fn wait_for_submission_at(
        &self,
        id: i32,
        timeout: Duration,
        pace: Pace,
    ) -> StressResult<(SubmissionStatus, SubmissionResponse)> {
        self.wait_until_terminal(
            "submission",
            id,
            timeout,
            pace,
            || self.get_submission(id),
            |s| match (s.status, &s.withheld) {
                (Some(status), _) => Polled::Status(status),
                (None, Some(Withheld::PluginOutage { outage })) => {
                    Polled::Outage(format!("{outage:?}"))
                }
                (None, _) => Polled::Withheld,
            },
        )
        .await
    }

    /// Poll a code run until it reaches a terminal status.
    pub async fn wait_for_code_run(
        &self,
        id: i32,
        timeout: Duration,
    ) -> StressResult<crate::dto::CodeRunResponse> {
        self.wait_until_terminal(
            "code run",
            id,
            timeout,
            Pace::CHECK,
            || self.get_code_run(id),
            |r| Polled::Status(r.status),
        )
        .await
        .map(|(_, run)| run)
    }

    /// Fetch every [`TERMINAL_POLL_INTERVAL`] until `status` of the fetched
    /// value is terminal, failing once `timeout` has passed.
    async fn wait_until_terminal<T, F>(
        &self,
        what: &str,
        id: i32,
        timeout: Duration,
        pace: Pace,
        fetch: impl Fn() -> F,
        status: impl Fn(&T) -> Polled,
    ) -> StressResult<(SubmissionStatus, T)>
    where
        F: std::future::Future<Output = StressResult<T>>,
    {
        let deadline = Instant::now() + timeout;
        loop {
            let value = fetch().await?;
            let (last, wait) = match status(&value) {
                Polled::Status(last) if last.is_terminal() => return Ok((last, value)),
                Polled::Status(last) => (format!("{last:?}"), pace.judging),
                Polled::Outage(outage) => {
                    self.0.meter.outage_polls.fetch_add(1, Ordering::Relaxed);
                    (format!("withheld, {outage}"), pace.outage)
                }
                Polled::Withheld => {
                    return Err(StressError::Other(anyhow::anyhow!(
                        "{what} {id}'s outcome is withheld from this client"
                    )));
                }
            };
            if Instant::now() >= deadline {
                return Err(StressError::Other(anyhow::anyhow!(
                    "{what} {id} did not reach a terminal status within {timeout:?} (last status = {last})"
                )));
            }
            tokio::time::sleep(wait).await;
        }
    }

    pub async fn get_json_path<R: DeserializeOwned>(&self, path: &str) -> StressResult<R> {
        self.send_json_with_retry::<(), R>(reqwest::Method::GET, path, None)
            .await
    }

    /// Reads `path` as a page of the web app does and returns how many bytes
    /// its answer held, the body itself dropped.
    pub async fn read_path(&self, path: &str) -> StressResult<usize> {
        self.read_revalidating(path, &mut None).await
    }

    /// Reads `path` again as the web app does a tagged answer: with the
    /// `ETag` of the answer held in `tag` as `If-None-Match`. Returns how
    /// many bytes the answer held, 0 when it was unchanged (304), and keeps
    /// the tag of a new answer in `tag`.
    pub async fn read_revalidating(
        &self,
        path: &str,
        tag: &mut Option<String>,
    ) -> StressResult<usize> {
        let resp = self
            .send_request_with_retry::<()>(reqwest::Method::GET, path, None, tag.as_deref())
            .await?;
        if resp.status() == StatusCode::NOT_MODIFIED && tag.is_some() {
            return Ok(0);
        }
        let new_tag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|value| value.to_str().ok())
            .map(ToOwned::to_owned);
        let body = decode_bytes(resp).await?;
        *tag = new_tag;
        Ok(body.len())
    }

    pub async fn get_public_bytes(&self, path: &str) -> StressResult<Vec<u8>> {
        let url = format!("{}{}", self.0.base_url, path);
        let resp = self
            .instrument_request(self.0.http.get(url))
            .send()
            .await
            .map_err(StressError::Network)?;
        decode_bytes(resp).await
    }

    pub async fn upload_plugin_archive(
        &self,
        _plugin_id: &str,
        tar_gz_bytes: &[u8],
    ) -> StressResult<()> {
        let url = format!("{}/api/v1/admin/plugins/upload", self.0.base_url);
        let bytes = tar_gz_bytes.to_vec();

        let send_once = |token: String| {
            let url = url.clone();
            let bytes = bytes.clone();
            let http = self.0.http.clone();
            async move {
                let part = multipart::Part::bytes(bytes)
                    .file_name("plugin.tar.gz")
                    .mime_str("application/gzip")
                    .map_err(StressError::Network)?;
                let form = multipart::Form::new().part("plugin", part);
                self.instrument_request(http.post(&url))
                    .bearer_auth(&token)
                    .multipart(form)
                    .send()
                    .await
                    .map_err(StressError::Network)
            }
        };

        let token = self.token_for_request().await?;
        let resp = send_once(token.clone()).await?;

        let resp = if resp.status() == StatusCode::UNAUTHORIZED && self.can_relogin() {
            self.renew(&token).await?;
            let new_token = self.token_snapshot().await;
            send_once(new_token).await?
        } else {
            resp
        };

        decode_unit(resp).await
    }

    /// POSTs the multipart form `form` builds to `path` and decodes the
    /// JSON answer, renewing its token once on a 401.
    async fn post_multipart<R: DeserializeOwned>(
        &self,
        path: &str,
        form: impl Fn() -> multipart::Form,
    ) -> StressResult<R> {
        let url = format!("{}{path}", self.0.base_url);
        let send_once = |token: String| {
            let request = self
                .instrument_request(self.0.http.post(&url))
                .bearer_auth(token)
                .multipart(form());
            async move { request.send().await.map_err(StressError::Network) }
        };
        let token = self.token_for_request().await?;
        let resp = send_once(token.clone()).await?;
        let resp = if resp.status() == StatusCode::UNAUTHORIZED && self.can_relogin() {
            self.renew(&token).await?;
            send_once(self.token_snapshot().await).await?
        } else {
            resp
        };
        decode_json(resp).await
    }

    /// Uploads `content` as a blob a plugin config refers to, returning
    /// the name and content hash the server stored it under.
    pub async fn upload_config_blob(
        &self,
        filename: &str,
        content: &[u8],
    ) -> StressResult<(String, String)> {
        #[derive(serde::Deserialize)]
        struct Uploaded {
            filename: String,
            content_hash: String,
        }
        let uploaded: Uploaded = self
            .post_multipart("/api/v1/config/upload", || {
                multipart::Form::new().part(
                    "file",
                    multipart::Part::bytes(content.to_vec()).file_name(filename.to_string()),
                )
            })
            .await?;
        Ok((uploaded.filename, uploaded.content_hash))
    }

    /// Adds `content` as a file every submission to `problem_id` in
    /// `language` is judged with.
    pub async fn upload_additional_file(
        &self,
        problem_id: i32,
        language: &str,
        filename: &str,
        content: &[u8],
    ) -> StressResult<()> {
        let _: serde_json::Value = self
            .post_multipart(
                &format!("/api/v1/problems/{problem_id}/additional-files"),
                || {
                    multipart::Form::new()
                        .part(
                            "file",
                            multipart::Part::bytes(content.to_vec())
                                .file_name(filename.to_string()),
                        )
                        .text("language", language.to_string())
                },
            )
            .await?;
        Ok(())
    }

    /// Writes plugin config `value` at `scope_path` (such as
    /// `/api/v1/problems/7`) for `plugin`'s `namespace`.
    pub async fn put_config(
        &self,
        scope_path: &str,
        plugin: &str,
        namespace: &str,
        value: &serde_json::Value,
    ) -> StressResult<()> {
        let _: serde_json::Value = self
            .send_json_with_retry(
                reqwest::Method::PUT,
                &format!("{scope_path}/config/{plugin}/{namespace}"),
                Some(&serde_json::json!({ "config": value })),
            )
            .await?;
        Ok(())
    }

    /// Deletes users `user_ids` (at most 1,000), each on its own; returns
    /// the server's account of what it deleted and refused.
    pub async fn delete_users(&self, user_ids: &[i32]) -> StressResult<serde_json::Value> {
        self.send_json_with_retry(
            reqwest::Method::DELETE,
            "/api/v1/users/bulk",
            Some(&serde_json::json!({ "user_ids": user_ids })),
        )
        .await
    }

    pub async fn disable_plugin(&self, plugin_id: &str) -> StressResult<()> {
        self.send_unit_with_retry::<()>(
            reqwest::Method::POST,
            &format!("/api/v1/admin/plugins/{}/disable", plugin_id),
            None,
        )
        .await
    }

    /// Opens a tab's live event stream joined to contest `contest_id`, as
    /// the web app does (`GET /events?contests=<id>`):
    /// with the current access token, and `Last-Event-ID` once the page
    /// has heard an event. Returns the answer and the token it was opened
    /// with, which [`Self::renew`] takes when the stream ends for a new one.
    pub(crate) async fn open_live_stream(
        &self,
        contest_id: i32,
        last_event_id: Option<&str>,
    ) -> StressResult<(reqwest::Response, String)> {
        let url = format!("{}/api/v1/events?contests={contest_id}", self.0.base_url);
        let token = self.token_for_request().await?;
        let mut req = self
            .instrument_request(self.0.http.get(&url))
            .bearer_auth(&token)
            .header(reqwest::header::ACCEPT, "text/event-stream");
        if let Some(id) = last_event_id {
            req = req.header("last-event-id", id);
        }
        let resp = req.send().await.map_err(StressError::Network)?;
        Ok((resp, token))
    }

    fn can_relogin(&self) -> bool {
        matches!(self.0.creds, AuthCreds::UsernamePassword { .. })
    }

    pub(crate) async fn token_snapshot(&self) -> String {
        self.0.token.read().await.clone()
    }

    async fn send_json_with_retry<B, R>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&B>,
    ) -> StressResult<R>
    where
        B: Serialize + ?Sized,
        R: DeserializeOwned,
    {
        let resp = self
            .send_request_with_retry(method, path, body, None)
            .await?;
        decode_json(resp).await
    }

    async fn send_unit_with_retry<B>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&B>,
    ) -> StressResult<()>
    where
        B: Serialize + ?Sized,
    {
        let resp = self
            .send_request_with_retry(method, path, body, None)
            .await?;
        decode_unit(resp).await
    }

    async fn send_bytes_with_retry<B>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&B>,
    ) -> StressResult<Vec<u8>>
    where
        B: Serialize + ?Sized,
    {
        let resp = self
            .send_request_with_retry(method, path, body, None)
            .await?;
        decode_bytes(resp).await
    }

    async fn send_request_with_retry<B>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&B>,
        if_none_match: Option<&str>,
    ) -> StressResult<reqwest::Response>
    where
        B: Serialize + ?Sized,
    {
        let url = format!("{}{}", self.0.base_url, path);

        let send_once = async |token: String| -> StressResult<reqwest::Response> {
            let mut req = self
                .instrument_request(self.0.http.request(method.clone(), &url))
                .bearer_auth(token);
            if let Some(b) = body {
                req = req.json(b);
            }
            if let Some(tag) = if_none_match {
                req = req.header(reqwest::header::IF_NONE_MATCH, tag);
            }
            req.send().await.map_err(StressError::Network)
        };

        // A read is sent again once when its connection fails, as the web app
        // retries a query that lost its connection: a kept-alive connection
        // the server closes as the request goes out fails that way.
        let send = async |token: String| -> StressResult<reqwest::Response> {
            match send_once(token.clone()).await {
                Err(StressError::Network(_)) if method == reqwest::Method::GET => {
                    send_once(token).await
                }
                sent => sent,
            }
        };
        let mut busy = 0;
        loop {
            let token = self.token_for_request().await?;
            let mut resp = send(token.clone()).await?;
            if resp.status() == StatusCode::UNAUTHORIZED && self.can_relogin() {
                self.renew(&token).await?;
                let new_token = self.token_snapshot().await;
                resp = send(new_token).await?;
            }
            if resp.status() != StatusCode::SERVICE_UNAVAILABLE || busy == BUSY_RETRIES {
                return Ok(resp);
            }
            busy += 1;
            self.0.meter.busy_retries.fetch_add(1, Ordering::Relaxed);
            tokio::time::sleep(retry_after(&resp).unwrap_or(BUSY_WAIT)).await;
        }
    }
}

/// The cookie the server keeps a browser's sign-in session in.
const REFRESH_COOKIE: &str = "broccoli_refresh";

/// How long a client waits to try again after an early renewal failed.
const RENEW_RETRY: Duration = Duration::from_secs(5);

/// The refresh cookie `resp` sets, if it sets one.
fn refresh_cookie(resp: &reqwest::Response) -> Option<String> {
    resp.headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|value| value.split(';').next()?.trim().split_once('='))
        .find(|(name, value)| *name == REFRESH_COOKIE && !value.is_empty())
        .map(|(_, value)| value.to_string())
}

/// The wait a busy answer's `Retry-After` names, in whole seconds.
pub(crate) fn retry_after(resp: &reqwest::Response) -> Option<Duration> {
    resp.headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}

async fn drain_error(resp: reqwest::Response) -> StressError {
    let status = resp.status().as_u16();
    let request_id = resp
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let body = resp.text().await.unwrap_or_default();

    match serde_json::from_str::<ErrorBody>(&body) {
        Ok(parsed) => StressError::Api {
            status,
            code: parsed.code,
            message: append_request_id(parsed.message, request_id),
        },
        Err(_) => StressError::Api {
            status,
            code: "UNKNOWN".to_string(),
            message: append_request_id(body, request_id),
        },
    }
}

fn append_request_id(message: String, request_id: Option<String>) -> String {
    match request_id {
        Some(id) if !id.is_empty() => format!("{message} (x-request-id: {id})"),
        _ => message,
    }
}

async fn decode_json<R: DeserializeOwned>(resp: reqwest::Response) -> StressResult<R> {
    if !resp.status().is_success() {
        return Err(drain_error(resp).await);
    }
    let body = resp.text().await.map_err(StressError::Network)?;
    serde_json::from_str::<R>(&body).map_err(|e| StressError::Decode(e.to_string()))
}

async fn decode_unit(resp: reqwest::Response) -> StressResult<()> {
    if !resp.status().is_success() {
        return Err(drain_error(resp).await);
    }
    Ok(())
}

async fn decode_bytes(resp: reqwest::Response) -> StressResult<Vec<u8>> {
    if !resp.status().is_success() {
        return Err(drain_error(resp).await);
    }
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(StressError::Network)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::Verdict;
    use crate::test_support::{client_with_login, contest_json, login_body, submission_json};
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, header, header_exists, method, path};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    fn busy() -> ResponseTemplate {
        ResponseTemplate::new(503)
            .insert_header("retry-after", "0")
            .set_body_json(json!({ "code": "PLUGIN_UNAVAILABLE", "message": "busy" }))
    }

    #[tokio::test]
    async fn a_busy_answer_is_sent_again_after_its_retry_after_and_counted() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/7"))
            .respond_with(busy())
            .up_to_n_times(2)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(submission_json(
                7,
                SubmissionStatus::Judged,
                Some(Verdict::Accepted),
            )))
            .with_priority(2)
            .mount(&server)
            .await;

        let submission = client.get_submission(7).await.expect("the third answer");
        assert_eq!(submission.status, Some(SubmissionStatus::Judged));
        assert_eq!(client.meter().busy_retries(), 2);
    }

    /// A server that drops its first connection unanswered and answers the
    /// next with `body`.
    async fn drops_the_first_connection(body: serde_json::Value) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            let (first, _) = listener.accept().await.expect("first connection");
            drop(first);
            let (mut second, _) = listener.accept().await.expect("second connection");
            let mut request = [0u8; 4096];
            let _ = second.read(&mut request).await;
            let body = body.to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            second.write_all(response.as_bytes()).await.expect("answer");
        });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn a_read_whose_connection_fails_is_sent_once_more() {
        let url = drops_the_first_connection(submission_json(
            7,
            SubmissionStatus::Judged,
            Some(Verdict::Accepted),
        ))
        .await;
        let client = Client::new(url, AuthCreds::Token("tok".into()))
            .await
            .expect("client builds");
        let submission = client
            .get_submission(7)
            .await
            .expect("the second connection");
        assert_eq!(submission.status, Some(SubmissionStatus::Judged));
    }

    #[tokio::test]
    async fn a_request_busy_past_its_retries_fails_with_the_busy_answer() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/7"))
            .respond_with(busy())
            .expect(u64::from(BUSY_RETRIES) + 1)
            .mount(&server)
            .await;

        let err = client.get_submission(7).await.expect_err("busy throughout");
        assert!(
            matches!(&err, StressError::Api { status: 503, code, .. } if code == "PLUGIN_UNAVAILABLE"),
            "got: {err}"
        );
        assert_eq!(client.meter().busy_retries(), u64::from(BUSY_RETRIES));
    }

    #[tokio::test]
    async fn a_submission_withheld_by_a_plugin_outage_is_polled_until_it_shows_its_status() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        let mut withheld = submission_json(7, SubmissionStatus::Judged, None);
        withheld["status"] = json!(null);
        withheld["withheld"] = json!({
            "reason": "plugin_outage",
            "outage": { "state": "disabled", "plugin_id": "beta" },
        });
        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(withheld))
            .up_to_n_times(2)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(submission_json(
                7,
                SubmissionStatus::Judged,
                Some(Verdict::Accepted),
            )))
            .with_priority(2)
            .mount(&server)
            .await;

        let (status, _) = client
            .wait_for_submission(7, Duration::from_secs(30))
            .await
            .expect("the status once the plugin decides");
        assert_eq!(status, SubmissionStatus::Judged);
        assert_eq!(client.meter().outage_polls(), 2);
    }

    #[tokio::test]
    async fn a_submission_hidden_from_its_viewer_fails_at_once() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;
        let mut hidden = submission_json(7, SubmissionStatus::Judged, None);
        hidden["status"] = json!(null);
        hidden["withheld"] = json!({ "reason": "hidden" });
        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(hidden))
            .expect(1)
            .mount(&server)
            .await;

        let err = client
            .wait_for_submission(7, Duration::from_secs(30))
            .await
            .expect_err("hidden for good");
        assert!(err.to_string().contains("withheld"), "got: {err}");
    }

    #[tokio::test]
    async fn login_uses_post_v1_auth_login_and_stores_token() {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .and(body_partial_json(json!({
                "username": "admin",
                "password": "secret"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(login_body("first-token")))
            .expect(1)
            .mount(&server)
            .await;

        let client = Client::new(
            server.uri(),
            AuthCreds::UsernamePassword {
                username: "admin".into(),
                password: "secret".into(),
            },
        )
        .await
        .expect("login succeeds");

        assert_eq!(client.0.token.read().await.as_str(), "first-token");
    }

    #[tokio::test]
    async fn get_submission_attaches_bearer_token() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "first-token").await;

        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/42"))
            .and(header("authorization", "Bearer first-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 42,
                "files": [],
                "language": "cpp",
                "status": "Pending",
                "user_id": 1,
                "username": "admin",
                "display_name": "admin",
                "problem_id": 3,
                "problem_title": "P",
                "contest_id": null,
                "contest_type": "beta",
                "judge_epoch": 0,
                "created_at": "2026-05-01T00:00:00Z",
                "result": null
            })))
            .expect(1)
            .mount(&server)
            .await;

        let s = client.get_submission(42).await.expect("ok");
        assert_eq!(s.id, 42);
    }

    #[tokio::test]
    async fn requests_include_run_and_request_ids() {
        let server = MockServer::start().await;
        let client = Client::new_with_run_id(
            server.uri(),
            AuthCreds::Token("static-token".into()),
            "profile-run-1".into(),
        )
        .await
        .expect("client builds");

        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/42"))
            .and(header("authorization", "Bearer static-token"))
            .and(header("x-broccoli-stress-run-id", "profile-run-1"))
            .and(header("x-request-id", "profile-run-1-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 42,
                "files": [],
                "language": "cpp",
                "status": "Pending",
                "user_id": 1,
                "username": "admin",
                "display_name": "admin",
                "problem_id": 3,
                "problem_title": "P",
                "contest_id": null,
                "contest_type": "beta",
                "judge_epoch": 0,
                "created_at": "2026-05-01T00:00:00Z",
                "result": null
            })))
            .expect(1)
            .mount(&server)
            .await;

        let s = client.get_submission(42).await.expect("ok");
        assert_eq!(s.id, 42);
    }

    #[tokio::test]
    async fn re_logs_in_once_on_401_when_creds_available() {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .respond_with(ResponseTemplate::new(200).set_body_json(login_body("old-token")))
            .up_to_n_times(1)
            .mount(&server)
            .await;

        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .respond_with(ResponseTemplate::new(200).set_body_json(login_body("new-token")))
            .expect(1)
            .mount(&server)
            .await;

        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/7"))
            .and(header("authorization", "Bearer old-token"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_json(json!({ "code": "TOKEN_INVALID", "message": "expired" })),
            )
            .expect(1)
            .mount(&server)
            .await;

        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/7"))
            .and(header("authorization", "Bearer new-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 7,
                "files": [],
                "language": "cpp",
                "status": "Pending",
                "user_id": 1,
                "username": "admin",
                "display_name": "admin",
                "problem_id": 3,
                "problem_title": "P",
                "contest_id": null,
                "contest_type": "beta",
                "judge_epoch": 0,
                "created_at": "2026-05-01T00:00:00Z",
                "result": null
            })))
            .expect(1)
            .mount(&server)
            .await;

        let client = Client::new(
            server.uri(),
            AuthCreds::UsernamePassword {
                username: "admin".into(),
                password: "secret".into(),
            },
        )
        .await
        .unwrap();

        assert_eq!(client.0.token.read().await.as_str(), "old-token");

        let s = client.get_submission(7).await.expect("retried ok");
        assert_eq!(s.id, 7);
        assert_eq!(client.0.token.read().await.as_str(), "new-token");
    }

    fn signed_in(token: &str, refresh: &str) -> ResponseTemplate {
        ResponseTemplate::new(200)
            .insert_header(
                "set-cookie",
                format!(
                    "broccoli_refresh={refresh}; HttpOnly; SameSite=Lax; Path=/; Max-Age=604800"
                )
                .as_str(),
            )
            .set_body_json(login_body(token))
    }

    /// A browser renews an expired access token with the refresh cookie its
    /// sign-in set, not with the password: a 401 sends that cookie, the
    /// request goes again with the token the refresh answers, and the next
    /// renewal sends the cookie the refresh set in its place.
    #[tokio::test]
    async fn a_401_renews_the_token_with_the_refresh_cookie_not_the_password() {
        let server = MockServer::start().await;
        let list = "/api/v1/contests/5/clarifications";
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .respond_with(signed_in("t1", "sel:one"))
            .expect(1)
            .mount(&server)
            .await;
        for (cookie, token, next) in [("sel:one", "t2", "sel:two"), ("sel:two", "t3", "sel:three")]
        {
            Mock::given(method("POST"))
                .and(path("/api/v1/auth/refresh"))
                .and(header(
                    "cookie",
                    format!("broccoli_refresh={cookie}").as_str(),
                ))
                .respond_with(signed_in(token, next))
                .expect(1)
                .mount(&server)
                .await;
        }
        let answer = |token: &str, status: u16| {
            Mock::given(method("GET"))
                .and(path(list))
                .and(header("authorization", format!("Bearer {token}").as_str()))
                .respond_with(ResponseTemplate::new(status).set_body_json(json!({ "data": [] })))
        };
        answer("t1", 401).expect(1).mount(&server).await;
        answer("t2", 200)
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        answer("t2", 401).expect(1).mount(&server).await;
        answer("t3", 200).expect(1).mount(&server).await;

        let client = Client::new(
            server.uri(),
            AuthCreds::UsernamePassword {
                username: "contestant".into(),
                password: "secret".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(client.read_path(list).await.expect("renewed once"), 11);
        assert_eq!(client.read_path(list).await.expect("renewed again"), 11);
        assert_eq!(client.0.token.read().await.as_str(), "t3");
    }

    /// As the web app does, a client renews its token at nine tenths of the
    /// lifetime the server gave it, before it expires: no request meets an
    /// expired token. A sign-in whose token has no life left is renewed
    /// before the next request.
    #[tokio::test]
    async fn a_token_is_renewed_before_it_expires_not_after_a_401() {
        let server = MockServer::start().await;
        let list = "/api/v1/contests/5/clarifications";
        let mut spent = login_body("t1");
        spent["expires_in"] = json!(0);
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .respond_with(signed_in("t1", "sel:one").set_body_json(spent))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/refresh"))
            .and(header("cookie", "broccoli_refresh=sel:one"))
            .respond_with(signed_in("t2", "sel:two"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(list))
            .and(header("authorization", "Bearer t1"))
            .respond_with(ResponseTemplate::new(401))
            .expect(0)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(list))
            .and(header("authorization", "Bearer t2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
            .expect(2)
            .mount(&server)
            .await;

        let client = Client::new(
            server.uri(),
            AuthCreds::UsernamePassword {
                username: "contestant".into(),
                password: "secret".into(),
            },
        )
        .await
        .unwrap();
        client.read_path(list).await.expect("renewed first");
        // The renewed token has most of its life left: no second renewal.
        client.read_path(list).await.expect("read again");
    }

    /// An early renewal the server cannot answer leaves the token in use:
    /// it still has a tenth of its life, so the read goes ahead with it.
    #[tokio::test]
    async fn a_failed_early_renewal_sends_the_token_it_has() {
        let server = MockServer::start().await;
        let list = "/api/v1/contests/5/clarifications";
        let mut spent = login_body("t1");
        spent["expires_in"] = json!(0);
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .respond_with(signed_in("t1", "sel:one").set_body_json(spent))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/refresh"))
            .respond_with(ResponseTemplate::new(503))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(list))
            .and(header("authorization", "Bearer t1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
            .expect(2)
            .mount(&server)
            .await;

        let client = Client::new(
            server.uri(),
            AuthCreds::UsernamePassword {
                username: "contestant".into(),
                password: "secret".into(),
            },
        )
        .await
        .unwrap();
        client
            .read_path(list)
            .await
            .expect("read with the token it has");
        // The next try waits: no second refresh straight away.
        client.read_path(list).await.expect("read again");
    }

    /// Requests that meet one expired token at once renew it once: a refresh
    /// token presented twice would end the session as reused.
    #[tokio::test]
    async fn requests_that_meet_one_expired_token_renew_it_once() {
        let server = MockServer::start().await;
        let list = "/api/v1/contests/5/clarifications";
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/login"))
            .respond_with(signed_in("t1", "sel:one"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/refresh"))
            .respond_with(signed_in("t2", "sel:two"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(list))
            .and(header("authorization", "Bearer t1"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_delay(Duration::from_millis(200))
                    .set_body_json(json!({ "code": "TOKEN_INVALID", "message": "expired" })),
            )
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(list))
            .and(header("authorization", "Bearer t2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
            .expect(2)
            .mount(&server)
            .await;

        let client = Client::new(
            server.uri(),
            AuthCreds::UsernamePassword {
                username: "contestant".into(),
                password: "secret".into(),
            },
        )
        .await
        .unwrap();
        let (a, b) = tokio::join!(client.read_path(list), client.read_path(list));
        a.expect("the first renews");
        b.expect("the second uses the renewed token");
    }

    /// A tagged answer is asked for again with its tag, an unchanged one
    /// costs no body, and a changed one's tag is held next.
    #[tokio::test]
    async fn a_tagged_read_is_revalidated_with_its_etag() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "t").await;
        let board = "/board";
        Mock::given(method("GET"))
            .and(path(board))
            .and(header("if-none-match", "\"v1\""))
            .respond_with(ResponseTemplate::new(304))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(board))
            .and(header("if-none-match", "\"v1\""))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("etag", "\"v2\"")
                    .set_body_string("changed"),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(board))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("etag", "\"v1\"")
                    .set_body_string("first"),
            )
            .expect(1)
            .mount(&server)
            .await;

        let mut tag = None;
        assert_eq!(client.read_revalidating(board, &mut tag).await.unwrap(), 5);
        assert_eq!(tag.as_deref(), Some("\"v1\""));
        assert_eq!(client.read_revalidating(board, &mut tag).await.unwrap(), 0);
        assert_eq!(client.read_revalidating(board, &mut tag).await.unwrap(), 7);
        assert_eq!(tag.as_deref(), Some("\"v2\""));
    }

    #[tokio::test]
    async fn token_only_creds_propagate_401_without_relogin() {
        let server = MockServer::start().await;

        Mock::given(method("GET"))
            .and(path("/api/v1/submissions/9"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_json(json!({ "code": "TOKEN_INVALID", "message": "no" })),
            )
            .expect(1)
            .mount(&server)
            .await;

        let client = Client::new(server.uri(), AuthCreds::Token("static-token".into()))
            .await
            .unwrap();

        let err = client.get_submission(9).await.expect_err("must fail");
        match err {
            StressError::Api {
                status,
                code,
                message: _,
            } => {
                assert_eq!(status, 401);
                assert_eq!(code, "TOKEN_INVALID");
            }
            other => panic!("wrong error variant: {:?}", other),
        }
    }

    #[tokio::test]
    async fn upload_plugin_sends_multipart_with_plugin_field() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "first-token").await;

        let archive = b"fake-tar-gz-bytes-payload-12345";
        let archive_vec = archive.to_vec();

        Mock::given(method("POST"))
            .and(path("/api/v1/admin/plugins/upload"))
            .and(header_exists("content-type"))
            .and(header("authorization", "Bearer first-token"))
            .and(MultipartFieldMatcher {
                field: "plugin",
                expected_bytes: archive_vec.clone(),
                expected_mime: "application/gzip",
            })
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "loaded" })))
            .expect(1)
            .mount(&server)
            .await;

        client
            .upload_plugin_archive("beta", archive)
            .await
            .expect("upload ok");
    }

    #[tokio::test]
    async fn api_errors_decode_into_stress_error_api() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "first-token").await;

        Mock::given(method("GET"))
            .and(path("/api/v1/problems/404"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(json!({ "code": "NOT_FOUND", "message": "no such problem" })),
            )
            .mount(&server)
            .await;

        let err = client.get_problem(404).await.expect_err("must fail");
        match err {
            StressError::Api {
                status,
                code,
                message,
            } => {
                assert_eq!(status, 404);
                assert_eq!(code, "NOT_FOUND");
                assert_eq!(message, "no such problem");
            }
            other => panic!("expected Api error, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn non_json_error_body_falls_back_to_unknown_code() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "first-token").await;

        Mock::given(method("GET"))
            .and(path("/api/v1/problems/500"))
            .respond_with(ResponseTemplate::new(500).set_body_string("plain text doom"))
            .mount(&server)
            .await;

        let err = client.get_problem(500).await.expect_err("must fail");
        match err {
            StressError::Api {
                status,
                code,
                message,
            } => {
                assert_eq!(status, 500);
                assert_eq!(code, "UNKNOWN");
                assert!(message.contains("plain text doom"));
            }
            other => panic!("expected Api fallback, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn delete_problem_treats_204_as_success() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "first-token").await;

        Mock::given(method("DELETE"))
            .and(path("/api/v1/problems/12"))
            .and(header("authorization", "Bearer first-token"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;

        client.delete_problem(12).await.expect("delete ok");
    }

    /// A scratch contest opens on the server's clock: a stress-test host
    /// whose own clock is years off still creates one that has started.
    #[tokio::test]
    async fn a_scratch_contest_is_timed_by_the_servers_clock() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;

        Mock::given(method("GET"))
            .and(path("/livez"))
            .respond_with(
                ResponseTemplate::new(200).insert_header("date", "Tue, 01 Jan 2030 10:00:00 GMT"),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/contests"))
            .and(body_partial_json(json!({
                "activate_time": "2030-01-01T09:59:00Z",
                "start_time": "2030-01-01T09:59:00Z",
                "end_time": "2030-01-02T10:00:00Z",
                "contest_type": "alpha"
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(contest_json(7, Some("alpha"))))
            .expect(1)
            .mount(&server)
            .await;

        let contest = crate::bootstrap::create_scratch_contest(&client, "alpha")
            .await
            .expect("contest created");
        assert_eq!(contest.id, 7);
    }

    #[tokio::test]
    async fn create_contest_posts_v1_contests_and_returns_response() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;

        Mock::given(method("POST"))
            .and(path("/api/v1/contests"))
            .and(header("authorization", "Bearer tok"))
            .and(body_partial_json(json!({
                "title": "stress-test scratch",
                "is_public": false,
                "contest_type": "alpha"
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(contest_json(7, Some("alpha"))))
            .expect(1)
            .mount(&server)
            .await;

        let req = CreateContestRequest {
            title: "stress-test scratch".into(),
            description: "auto".into(),
            activate_time: None,
            start_time: chrono::Utc::now(),
            end_time: chrono::Utc::now() + chrono::Duration::hours(24),
            deactivate_time: None,
            is_public: false,
            submissions_visible: None,
            show_compile_output: None,
            show_participants_list: None,
            public_results: None,
            contest_type: "alpha".into(),
        };
        let resp = client.create_contest(&req).await.expect("ok");
        assert_eq!(resp.id, 7);
    }

    #[tokio::test]
    async fn add_problem_to_contest_posts_v1_contests_id_problems() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;

        Mock::given(method("POST"))
            .and(path("/api/v1/contests/7/problems"))
            .and(header("authorization", "Bearer tok"))
            .and(body_partial_json(json!({ "problem_id": 11, "label": "A" })))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({
                "contest_id": 7,
                "problem_id": 11,
                "label": "A",
                "position": 0,
                "problem_title": "stress-test:ab-cpp-ac"
            })))
            .expect(1)
            .mount(&server)
            .await;

        let req = AddContestProblemRequest {
            problem_id: 11,
            label: "A".into(),
            position: None,
        };
        let resp = client.add_problem_to_contest(7, &req).await.expect("ok");
        assert_eq!(resp.problem_id, 11);
        assert_eq!(resp.label, "A");
    }

    #[tokio::test]
    async fn delete_contest_treats_204_as_success() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;

        Mock::given(method("DELETE"))
            .and(path("/api/v1/contests/7"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;

        client.delete_contest(7).await.expect("ok");
    }

    #[tokio::test]
    async fn create_contest_submission_targets_contest_problem_path() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "tok").await;

        Mock::given(method("POST"))
            .and(path("/api/v1/contests/7/problems/11/submissions"))
            .and(header("authorization", "Bearer tok"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({
                "id": 99,
                "files": [],
                "language": "cpp",
                "status": "Pending",
                "user_id": 1,
                "username": "admin",
                "display_name": "admin",
                "problem_id": 11,
                "problem_title": "stress-test:ab-cpp-ac",
                "contest_id": 7,
                "contest_type": "alpha",
                "judge_epoch": 0,
                "created_at": "2026-05-01T00:00:00Z",
                "result": null
            })))
            .expect(1)
            .mount(&server)
            .await;

        let req = CreateSubmissionRequest {
            files: vec![],
            language: "cpp".into(),
            contest_type: None,
        };
        let s = client
            .create_contest_submission(7, 11, &req)
            .await
            .expect("ok");
        assert_eq!(s.id, 99);
        assert_eq!(s.contest_id, Some(7));
    }

    #[tokio::test]
    async fn list_registries_uses_public_endpoint_without_auth() {
        let server = MockServer::start().await;
        let client = client_with_login(&server, "ignored-token").await;

        Mock::given(method("GET"))
            .and(path("/api/v1/plugins/registries"))
            .and(NoBearerHeader)
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "problem_types": ["problem-a", "interactive"],
                "checker_formats": ["exact", "tokens"],
                "default_checker_format": "lines",
                "contest_types": ["alpha", "beta"],
                "practice_contest_types": ["alpha"],
                "languages": [],
                "evaluators": [],
                "contest_type_handlers": [],
                "hooks": []
            })))
            .expect(1)
            .mount(&server)
            .await;

        let r = client.list_registries().await.expect("registries ok");
        assert_eq!(r.problem_types, vec!["problem-a", "interactive"]);
        assert_eq!(r.contest_types, vec!["alpha", "beta"]);
        assert_eq!(r.checker_formats, vec!["exact", "tokens"]);
    }

    struct NoBearerHeader;

    impl wiremock::Match for NoBearerHeader {
        fn matches(&self, req: &Request) -> bool {
            !req.headers.iter().any(|(name, value)| {
                name.as_str().eq_ignore_ascii_case("authorization")
                    && value.as_bytes().starts_with(b"Bearer ")
            })
        }
    }

    struct MultipartFieldMatcher {
        field: &'static str,
        expected_bytes: Vec<u8>,
        expected_mime: &'static str,
    }

    impl wiremock::Match for MultipartFieldMatcher {
        fn matches(&self, req: &Request) -> bool {
            let ct = match req.headers.get("content-type") {
                Some(v) => v.to_str().unwrap_or(""),
                None => return false,
            };
            let boundary = match ct.split("boundary=").nth(1) {
                Some(b) => b.trim_matches('"'),
                None => return false,
            };

            let body = &req.body;
            let delimiter = format!("--{}", boundary);
            let parts: Vec<&[u8]> = split_bytes(body, delimiter.as_bytes());

            for part in parts {
                if part.is_empty() || part.starts_with(b"--") {
                    continue;
                }
                let part = part.strip_prefix(b"\r\n").unwrap_or(part);
                let split_at = match find_subsequence(part, b"\r\n\r\n") {
                    Some(idx) => idx,
                    None => continue,
                };
                let (headers_raw, rest) = part.split_at(split_at);
                let body_part = &rest[4..];
                let body_part = body_part.strip_suffix(b"\r\n").unwrap_or(body_part);

                let headers = std::str::from_utf8(headers_raw).unwrap_or("");
                let name_token = format!("name=\"{}\"", self.field);
                if !headers.contains(&name_token) {
                    continue;
                }

                let mime_ok = headers.lines().any(|line| {
                    line.to_ascii_lowercase().starts_with("content-type:")
                        && line.to_ascii_lowercase().contains(self.expected_mime)
                });

                let bytes_ok = body_part == self.expected_bytes.as_slice();
                return mime_ok && bytes_ok;
            }
            false
        }
    }

    fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    fn split_bytes<'a>(haystack: &'a [u8], delimiter: &[u8]) -> Vec<&'a [u8]> {
        let mut out = Vec::new();
        let mut start = 0;
        while start < haystack.len() {
            match find_subsequence(&haystack[start..], delimiter) {
                Some(idx) => {
                    out.push(&haystack[start..start + idx]);
                    start += idx + delimiter.len();
                }
                None => {
                    out.push(&haystack[start..]);
                    break;
                }
            }
        }
        out
    }
}

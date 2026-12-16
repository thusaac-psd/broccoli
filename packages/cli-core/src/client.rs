use crate::ids::{ContestId, ProblemId};
use anyhow::Context;
use broccoli_api_types::auth::{
    CliRefreshRequest, CliTokenResponse, DeviceCodeResponse, DeviceTokenRequest, LoginRequest,
    LoginResponse, MeResponse,
};
use broccoli_api_types::clarification::{
    ClarificationListResponse, ClarificationResponse, CreateClarificationRequest,
};
use broccoli_api_types::code_run::{CodeRunResponse, CustomTestCaseInput, RunCodeRequest};
use broccoli_api_types::contest::{
    ContestListItem, ContestListResponse, ContestProblemResponse, ContestResponse,
    ContestUserContextResponse,
};
use broccoli_api_types::error::ErrorBody;
use broccoli_api_types::plugin::{
    LanguageRegistryItem, PluginArchiveSummary, PluginReplaces, PluginUploadResponse,
    RegistriesResponse,
};
use broccoli_api_types::problem::{ProblemResponse, ProblemSamplesResponse};
use broccoli_api_types::submission::{
    CreateSubmissionRequest, SubmissionFileDto, SubmissionListResponse, SubmissionResponse,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use std::time::Instant;

use crate::clock::ServerClock;
use crate::credentials::{CredentialsFile, StoredTokens};
use crate::server::ServerUrl;
use crate::session::{Exchange, Session, SessionError};

/// Why a request failed, in a form callers can act on.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The session is rejected (log in again) or temporarily unavailable.
    #[error(transparent)]
    Session(#[from] SessionError),
    /// The server could not be reached.
    #[error("{}", cause.describe(server))]
    Network {
        server: ServerUrl,
        cause: NetworkCause,
    },
    /// The request could not be built, so nothing was sent: a bug in the
    /// caller, never a network failure.
    #[error("Could not build the request to {url}: {detail}.")]
    InvalidRequest { url: String, detail: String },
    /// Something answered at the address, but not the Broccoli API: a route
    /// the API has was missing (404/405 without the API's error body), or a
    /// success carried a body that is not the API's.
    #[error(
        "{server} does not look like a Broccoli server ({detail}). \
         Check the address: it is the URL you open the judge at in a browser."
    )]
    NotBroccoli { server: ServerUrl, detail: String },
    /// The API answered a route it has with JSON this client cannot read:
    /// a field it needs is missing or of another type. The server is a
    /// Broccoli server, of a version that answers differently.
    #[error(
        "{server} gave an unexpected answer to {route} ({detail}). \
         The server may run a different version of Broccoli than this client."
    )]
    UnexpectedAnswer {
        server: ServerUrl,
        route: String,
        detail: String,
    },
    /// The server answered with an error.
    #[error(transparent)]
    Api(#[from] ApiError),
}

/// Why a server could not be reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkCause {
    /// Nothing accepted the connection at the address.
    Refused,
    /// The host name does not resolve.
    HostNotFound,
    /// The server did not answer in time.
    TimedOut,
    /// Anything else the transport reported.
    Other(String),
}

impl NetworkCause {
    fn of(e: &ureq::Error) -> Self {
        match e {
            ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::ConnectionRefused => {
                Self::Refused
            }
            ureq::Error::ConnectionFailed => Self::Refused,
            ureq::Error::HostNotFound => Self::HostNotFound,
            ureq::Error::Timeout(_) => Self::TimedOut,
            ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => Self::TimedOut,
            other => Self::Other(other.to_string()),
        }
    }

    fn describe(&self, server: &ServerUrl) -> String {
        match self {
            Self::Refused => format!(
                "Nothing is listening at {server}: the connection was refused. \
                 Check the address and port, and that the server is running."
            ),
            Self::HostNotFound => {
                format!("The host of {server} cannot be found. Check the address.")
            }
            Self::TimedOut => {
                format!("{server} did not answer in time. Check your network connection.")
            }
            Self::Other(cause) => {
                format!("Could not reach {server}: {cause}. Check your network connection.")
            }
        }
    }
}

pub type ClientResult<T> = Result<T, ClientError>;

type Response = http::Response<ureq::Body>;

/// How many contests one page of [`Client::contests`] asks for: the most the
/// server serves in one page.
const CONTEST_PAGE: &str = "100";

/// The cookie the server reads a refresh token from.
const REFRESH_COOKIE: &str = "broccoli_refresh";

/// The header that makes a POST happen once ([`Client::post_once`]).
const IDEMPOTENCY_KEY_HEADER: &str = "Idempotency-Key";

/// The server's answer to a key whose first request is still running.
const IDEMPOTENCY_KEY_IN_PROGRESS: &str = "IDEMPOTENCY_KEY_IN_PROGRESS";

/// How long a submission's sends may take in all: past the server's own
/// request deadline (60 seconds), so the server answers before this gives up.
const SUBMIT_DEADLINE: std::time::Duration = std::time::Duration::from_secs(100);

/// The pause before a submission is sent again.
const SUBMIT_RESEND_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// A fresh idempotency key: 128 random bits, as hex.
fn idempotency_key() -> String {
    format!("{:032x}", rand::random::<u128>())
}

/// API client over one [`Session`]. On a 401 it refreshes the session once and
/// resends the request. Clones of the session share its token rotation, so the
/// client is `Send + Sync` and can be shared across threads.
pub struct Client {
    session: Session,
    agent: ureq::Agent,
    clock: ServerClock,
}

impl Client {
    pub fn new(session: Session) -> Self {
        let agent = crate::tls::build_agent(
            Some(std::time::Duration::from_secs(10)),
            Some(std::time::Duration::from_secs(30)),
        );
        Self {
            session,
            agent,
            clock: ServerClock::default(),
        }
    }

    /// A client for the unauthenticated endpoints (login, device flow).
    pub fn anonymous(server: &ServerUrl) -> Self {
        Self::new(Session::explicit(server.clone(), String::new()))
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn server(&self) -> &ServerUrl {
        self.session.server()
    }

    /// The server's clock, estimated from the responses this client has
    /// received.
    pub fn clock(&self) -> &ServerClock {
        &self.clock
    }

    /// Send the request `send` builds, timing it for the server clock.
    fn timed(
        &self,
        send: impl FnOnce() -> Result<Response, ureq::Error>,
    ) -> Result<Response, ureq::Error> {
        let sent = Instant::now();
        let resp = send()?;
        let date = resp.headers().get(http::header::DATE);
        self.clock
            .observe_header(sent, Instant::now(), date.and_then(|d| d.to_str().ok()));
        Ok(resp)
    }

    fn url(&self, path: &str) -> String {
        self.server().join(path)
    }

    /// What a request to `url` that failed with `e` means: a request that
    /// could not be built never left, so it is not the network's fault.
    fn transport(&self, url: &str, e: ureq::Error) -> ClientError {
        match e {
            ureq::Error::Http(_) | ureq::Error::BadUri(_) => ClientError::InvalidRequest {
                url: url.to_string(),
                detail: e.to_string(),
            },
            e => ClientError::Network {
                server: self.server().clone(),
                cause: NetworkCause::of(&e),
            },
        }
    }

    /// Send an authenticated request built by `send` (given the bearer
    /// header). On 401 a stored session is refreshed and the request resent
    /// once; an explicit token's 401 is the answer.
    fn authorized(
        &self,
        url: &str,
        send: impl Fn(&str) -> Result<Response, ureq::Error>,
    ) -> ClientResult<Response> {
        let token = self.session.bearer()?;
        let resp = self
            .timed(|| send(&format!("Bearer {token}")))
            .map_err(|e| self.transport(url, e))?;
        if resp.status().as_u16() != 401 || !self.session.can_refresh() {
            return Ok(resp);
        }
        self.session
            .refresh(&token, |refresh| self.exchange(refresh))?;
        let token = self.session.bearer()?;
        self.timed(|| send(&format!("Bearer {token}")))
            .map_err(|e| self.transport(url, e))
    }

    /// Refresh the session after the server answered 401 to a request that
    /// carried `used`, for a caller that sends its own requests with
    /// [`Session::bearer`]. Returns once a request may be retried; a refused
    /// refresh ends the session ([`SessionError::Rejected`]).
    pub fn renew(&self, used: &str) -> Result<(), SessionError> {
        self.session.refresh(used, |refresh| self.exchange(refresh))
    }

    /// Present a refresh token to `POST /auth/cli-refresh`.
    fn exchange(&self, refresh_token: &str) -> Exchange {
        let sent = self.timed(|| {
            self.agent
                .post(&self.url("/api/v1/auth/cli-refresh"))
                .send_json(CliRefreshRequest {
                    refresh_token: refresh_token.to_string(),
                })
        });
        let resp = match sent {
            Ok(resp) => resp,
            Err(e) => return Exchange::unreachable(e.to_string()),
        };
        match resp.status().as_u16() {
            200 => match resp.into_body().read_json::<CliTokenResponse>() {
                Ok(body) => Exchange::Rotated(StoredTokens {
                    token: body.token,
                    refresh_token: body.refresh_token,
                }),
                Err(e) => Exchange::unreachable(format!("unreadable refresh response: {e}")),
            },
            status => {
                let retry_after = retry_after(&resp);
                refused_or_unreachable(status, ApiError::from_response(resp), retry_after)
            }
        }
    }

    fn get(&self, path: &str) -> ClientResult<Response> {
        self.get_query(path, &[])
    }

    /// GET `path` with `query` appended, each value percent-encoded.
    fn get_query(&self, path: &str, query: &[(&str, &str)]) -> ClientResult<Response> {
        let url = self.url(path);
        self.authorized(&url, |bearer| {
            self.agent
                .get(&url)
                .query_pairs(query.iter().copied())
                .header("Authorization", bearer)
                .call()
        })
    }

    fn post<B: Serialize>(&self, path: &str, body: &B) -> ClientResult<Response> {
        let url = self.url(path);
        self.authorized(&url, |bearer| {
            self.agent
                .post(&url)
                .header("Authorization", bearer)
                .send_json(body)
        })
    }

    /// POST a submission once, whatever the network does: every send carries
    /// one `Idempotency-Key`, so a resend after a lost answer replays the
    /// server's first answer instead of submitting again. The sends share one
    /// deadline, past the server's own request deadline, so a slow answer
    /// still arrives and a server that never answers costs at most that long.
    /// A send that never reached the server's answer (no connection, a
    /// timeout, a proxy's 502, 503 or 504) or found the first send still
    /// running is sent again while the deadline allows; any other answer is
    /// the answer.
    fn post_once<B: Serialize>(&self, path: &str, body: &B) -> ClientResult<Response> {
        let url = self.url(path);
        let key = idempotency_key();
        let deadline = Instant::now() + SUBMIT_DEADLINE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let sent = self.authorized(&url, |bearer| {
                self.agent
                    .post(&url)
                    .config()
                    .timeout_global(Some(left))
                    .build()
                    .header("Authorization", bearer)
                    .header(IDEMPOTENCY_KEY_HEADER, &key)
                    .send_json(body)
            });
            let resend = match &sent {
                Err(ClientError::Network { .. }) => true,
                Ok(resp) => matches!(resp.status().as_u16(), 502..=504),
                Err(_) => false,
            };
            let sent = match sent {
                Ok(resp) if resp.status().as_u16() == 409 => {
                    let error = ApiError::from_response(resp);
                    if error.code != IDEMPOTENCY_KEY_IN_PROGRESS {
                        return Err(error.into());
                    }
                    Err(error.into())
                }
                other if !resend => return other,
                other => other,
            };
            if Instant::now() + SUBMIT_RESEND_WAIT >= deadline {
                return sent;
            }
            std::thread::sleep(SUBMIT_RESEND_WAIT);
        }
    }

    fn delete(&self, path: &str) -> ClientResult<Response> {
        let url = self.url(path);
        self.authorized(&url, |bearer| {
            self.agent
                .delete(&url)
                .header("Authorization", bearer)
                .call()
        })
    }

    /// POST to an endpoint that needs no session.
    fn post_anonymous<B: Serialize>(&self, path: &str, body: &B) -> ClientResult<Response> {
        let url = self.url(path);
        self.timed(|| self.agent.post(&url).send_json(body))
            .map_err(|e| self.transport(&url, e))
    }

    /// Pass a success through; turn anything else into the error it means.
    fn check_status(&self, resp: Response) -> ClientResult<Response> {
        if resp.status().is_success() {
            Ok(resp)
        } else {
            Err(self.failure(resp))
        }
    }

    /// The error a non-2xx answer means. A 404 or 405 without the API's
    /// error body comes from something other than the API: a wrong port, a
    /// path prefix the server is not mounted under, another web server.
    fn failure(&self, resp: Response) -> ClientError {
        let error = ApiError::from_response(resp);
        if error.code == ApiError::UNSTRUCTURED && matches!(error.status, 404 | 405) {
            return ClientError::NotBroccoli {
                server: self.server().clone(),
                detail: format!("it answered {} to an API request", error.status),
            };
        }
        error.into()
    }

    fn parse_response<T: DeserializeOwned>(&self, resp: Response) -> ClientResult<T> {
        let resp = self.check_status(resp)?;
        self.read_answer(resp)
    }

    /// Read a success's body as `T`. A body that is not JSON comes from
    /// something other than the API; JSON that is not a `T` is the API's
    /// answer in a shape this client does not know.
    fn read_answer<T: DeserializeOwned>(&self, resp: Response) -> ClientResult<T> {
        use ureq::ResponseExt;
        let route = resp.get_uri().path().to_owned();
        let not_api = |detail: String| ClientError::NotBroccoli {
            server: self.server().clone(),
            detail,
        };
        let value: serde_json::Value = resp
            .into_body()
            .read_json()
            .map_err(|e| not_api(format!("its answer is not the API's: {e}")))?;
        serde_json::from_value(value).map_err(|e| ClientError::UnexpectedAnswer {
            server: self.server().clone(),
            route,
            detail: e.to_string(),
        })
    }

    fn parse_empty(&self, resp: Response) -> ClientResult<()> {
        self.check_status(resp).map(drop)
    }

    /// Publish a packaged plugin archive the way the admin UI does: inspect
    /// it to learn what the fleet publishes under its id now, then upload it
    /// stating that as `replaces`. Transient failures are retried with
    /// exponential backoff, and a token that expires mid `plugin watch` is
    /// refreshed like any other request.
    pub fn publish_plugin(&self, archive: &[u8]) -> ClientResult<PluginUploadResponse> {
        let summary: PluginArchiveSummary = self.retrying_transient(|| {
            let resp = self.post_archive("/api/v1/admin/plugins/upload/inspect", archive, None)?;
            self.parse_response(resp)
        })?;
        let replaces = summary.replaces();
        self.retrying_transient(|| {
            let resp =
                self.post_archive("/api/v1/admin/plugins/upload", archive, Some(&replaces))?;
            self.parse_response(resp)
        })
    }

    /// Send `archive` as the `plugin` field of a `multipart/form-data` form,
    /// with the `replaces` field when given.
    fn post_archive(
        &self,
        path: &str,
        archive: &[u8],
        replaces: Option<&PluginReplaces>,
    ) -> ClientResult<Response> {
        let boundary = "----broccolicli7MA4YWxkTrZu0gWupload";
        let mut body = Vec::with_capacity(archive.len() + 512);
        if let Some(replaces) = replaces {
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"replaces\"\r\n\r\n{}\r\n",
                    replaces.form_value()
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            b"Content-Disposition: form-data; name=\"plugin\"; filename=\"plugin.tar.gz\"\r\n",
        );
        body.extend_from_slice(b"Content-Type: application/gzip\r\n\r\n");
        body.extend_from_slice(archive);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let content_type = format!("multipart/form-data; boundary={boundary}");
        let url = self.url(path);
        self.authorized(&url, |bearer| {
            self.agent
                .post(&url)
                .header("Authorization", bearer)
                .header("Content-Type", &content_type)
                .send(&body[..])
        })
    }

    /// Run `request` again while it fails transiently (the network, or a
    /// 5xx answer), backing off exponentially between attempts.
    fn retrying_transient<T>(&self, request: impl Fn() -> ClientResult<T>) -> ClientResult<T> {
        const MAX_RETRIES: u32 = 3;
        const INITIAL_DELAY: std::time::Duration = std::time::Duration::from_secs(2);
        const MAX_DELAY: std::time::Duration = std::time::Duration::from_secs(30);

        let mut attempt = 0;
        loop {
            let result = request();
            let transient = match &result {
                Err(ClientError::Network { .. }) => true,
                Err(ClientError::Api(e)) => e.status >= 500,
                _ => false,
            };
            if !transient || attempt == MAX_RETRIES {
                return result;
            }
            std::thread::sleep(crate::backoff::exponential(
                INITIAL_DELAY,
                attempt,
                MAX_DELAY,
            ));
            attempt += 1;
        }
    }

    pub fn login(&self, username: &str, password: &str) -> ClientResult<LoginResponse> {
        let body = LoginRequest {
            username: username.to_string(),
            password: password.to_string(),
        };
        let resp = self.post_anonymous("/api/v1/auth/login", &body)?;
        self.parse_response(resp)
    }

    /// End the session `refresh_token` belongs to on the server, so no copy
    /// of the token pair keeps working. `POST /auth/logout` revokes the
    /// refresh token it finds in the refresh cookie, where the web client
    /// keeps it.
    pub fn logout(&self, refresh_token: &str) -> ClientResult<()> {
        let url = self.url("/api/v1/auth/logout");
        let resp = self
            .timed(|| {
                self.agent
                    .post(&url)
                    .header("Cookie", format!("{REFRESH_COOKIE}={refresh_token}"))
                    .send_empty()
            })
            .map_err(|e| self.transport(&url, e))?;
        self.parse_empty(resp)
    }

    pub fn request_device_code(&self) -> ClientResult<DeviceCodeResponse> {
        let resp = self.post_anonymous("/api/v1/auth/device-code", &serde_json::json!({}))?;
        self.parse_response(resp)
    }

    /// Poll the device flow. The server answers a pending, slowed-down or
    /// expired code with 400 and an RFC 8628 `error`, which is returned as a
    /// [`PollResponse`] rather than an error.
    pub fn poll_device_token(&self, device_code: &str) -> ClientResult<PollResponse> {
        let body = DeviceTokenRequest {
            device_code: device_code.to_string(),
        };
        let resp = self.post_anonymous("/api/v1/auth/device-token", &body)?;
        match resp.status().as_u16() {
            200 | 400 => self.read_answer(resp),
            _ => Err(self.failure(resp)),
        }
    }

    pub fn me(&self) -> ClientResult<MeResponse> {
        let resp = self.get("/api/v1/auth/me")?;
        self.parse_response(resp)
    }

    /// Exchange the access token for a refresh token; called once after login.
    pub fn issue_cli_token(&self) -> ClientResult<CliTokenResponse> {
        let resp = self.post("/api/v1/auth/cli-token", &serde_json::json!({}))?;
        self.parse_response(resp)
    }

    /// Plugin names as the server's English catalog gives them, read the
    /// first time one is named. A catalog that cannot be read names every
    /// plugin by its id.
    pub fn plugin_names(&self) -> crate::model::PluginNames<'_> {
        crate::model::PluginNames::new(move || {
            self.get("/api/v1/i18n/translations/en")
                .and_then(|resp| self.parse_response(resp))
                .unwrap_or_default()
        })
    }

    /// The languages the server's plugins registered, with the file
    /// extensions each one claims.
    pub fn languages(&self) -> ClientResult<Vec<LanguageRegistryItem>> {
        let resp = self.get("/api/v1/plugins/registries")?;
        let registries: RegistriesResponse = self.parse_response(resp)?;
        Ok(registries.languages)
    }

    /// Every contest the caller can see, newest first, or only those whose
    /// title contains `search` (ignoring case, as the server matches it).
    /// The server pages its answer; this reads every page.
    pub fn contests(&self, search: Option<&str>) -> ClientResult<Vec<ContestListItem>> {
        let search = search.map(str::trim).filter(|s| !s.is_empty());
        let mut contests = Vec::new();
        for page in 1.. {
            let page = page.to_string();
            let mut query = vec![("page", page.as_str()), ("per_page", CONTEST_PAGE)];
            query.extend(search.map(|s| ("search", s)));
            let resp = self.get_query("/api/v1/contests", &query)?;
            let answer: ContestListResponse = self.parse_response(resp)?;
            contests.extend(answer.data);
            if answer.pagination.page >= answer.pagination.total_pages {
                break;
            }
        }
        Ok(contests)
    }

    pub fn get_contest(&self, id: ContestId) -> ClientResult<ContestResponse> {
        let resp = self.get(&format!("/api/v1/contests/{}", id))?;
        self.parse_response(resp)
    }

    pub fn get_contest_my_info(&self, id: ContestId) -> ClientResult<ContestUserContextResponse> {
        let resp = self.get(&format!("/api/v1/contests/{}/me", id))?;
        self.parse_response(resp)
    }

    pub fn register_for_contest(&self, id: ContestId) -> ClientResult<()> {
        let resp = self.post(
            &format!("/api/v1/contests/{}/register", id),
            &serde_json::json!({}),
        )?;
        self.parse_empty(resp)
    }

    /// DELETE on the register path.
    pub fn unregister_from_contest(&self, id: ContestId) -> ClientResult<()> {
        let resp = self.delete(&format!("/api/v1/contests/{}/register", id))?;
        self.parse_empty(resp)
    }

    pub fn list_contest_problems(
        &self,
        contest_id: ContestId,
    ) -> ClientResult<Vec<ContestProblemResponse>> {
        let resp = self.get(&format!("/api/v1/contests/{}/problems", contest_id))?;
        self.parse_response(resp)
    }

    pub fn list_clarifications(
        &self,
        contest_id: ContestId,
    ) -> ClientResult<ClarificationListResponse> {
        let resp = self.get(&format!("/api/v1/contests/{}/clarifications", contest_id))?;
        self.parse_response(resp)
    }

    pub fn create_clarification(
        &self,
        contest_id: ContestId,
        content: &str,
        problem_id: Option<ProblemId>,
    ) -> ClientResult<ClarificationResponse> {
        let body = CreateClarificationRequest {
            content: content.to_string(),
            clarification_type: "question".to_string(),
            recipient_id: None,
            is_public: None,
            problem_id: problem_id.map(ProblemId::get),
        };
        let resp = self.post(
            &format!("/api/v1/contests/{}/clarifications", contest_id),
            &body,
        )?;
        self.parse_response(resp)
    }

    /// A standalone problem, read outside every contest. A problem reached
    /// through a contest must use [`Client::get_contest_problem`] instead, or
    /// another contest holding the same problem can hide it.
    pub fn get_problem(&self, problem_id: ProblemId) -> ClientResult<ProblemResponse> {
        let resp = self.get(&format!("/api/v1/problems/{}", problem_id))?;
        self.parse_response(resp)
    }

    /// A problem's statement, read through the contest it belongs to so the
    /// server decides visibility for that contest only.
    pub fn get_contest_problem(
        &self,
        contest_id: ContestId,
        problem_id: ProblemId,
    ) -> ClientResult<ProblemResponse> {
        let resp = self.get(&format!(
            "/api/v1/contests/{}/problems/{}",
            contest_id, problem_id
        ))?;
        self.parse_response(resp)
    }

    pub fn get_contest_problem_samples(
        &self,
        contest_id: ContestId,
        problem_id: ProblemId,
    ) -> ClientResult<ProblemSamplesResponse> {
        let resp = self.get(&format!(
            "/api/v1/contests/{}/problems/{}/samples",
            contest_id, problem_id
        ))?;
        self.parse_response(resp)
    }

    pub fn create_contest_submission(
        &self,
        contest_id: ContestId,
        problem_id: ProblemId,
        files: Vec<SubmissionFileDto>,
        language: &str,
        contest_type: Option<&str>,
    ) -> ClientResult<SubmissionResponse> {
        let body = CreateSubmissionRequest {
            files,
            language: language.to_string(),
            contest_type: contest_type.map(String::from),
        };
        let resp = self.post_once(
            &format!(
                "/api/v1/contests/{}/problems/{}/submissions",
                contest_id, problem_id
            ),
            &body,
        )?;
        self.parse_response(resp)
    }

    /// Standalone submission, outside any contest.
    pub fn create_submission(
        &self,
        problem_id: ProblemId,
        files: Vec<SubmissionFileDto>,
        language: &str,
        contest_type: Option<&str>,
    ) -> ClientResult<SubmissionResponse> {
        let body = CreateSubmissionRequest {
            files,
            language: language.to_string(),
            contest_type: contest_type.map(String::from),
        };
        let resp = self.post_once(
            &format!("/api/v1/problems/{}/submissions", problem_id),
            &body,
        )?;
        self.parse_response(resp)
    }

    pub fn get_submission(&self, id: &str) -> ClientResult<SubmissionResponse> {
        let resp = self.get(&format!("/api/v1/submissions/{}", id))?;
        self.parse_response(resp)
    }

    /// List submissions for a contest/problem, one page at a time; `user_id`
    /// scopes to one contestant. `cursor` is the previous page's
    /// `pagination.next_cursor` (URL-safe already); omit it for the first page.
    pub fn list_contest_submissions(
        &self,
        contest_id: ContestId,
        problem_id: Option<ProblemId>,
        user_id: Option<i32>,
        cursor: Option<&str>,
        per_page: Option<u32>,
    ) -> ClientResult<SubmissionListResponse> {
        let mut path = format!("/api/v1/contests/{}/submissions", contest_id);
        let mut params: Vec<String> = Vec::new();
        if let Some(pid) = problem_id {
            params.push(format!("problem_id={pid}"));
        }
        if let Some(uid) = user_id {
            params.push(format!("user_id={}", uid));
        }
        if let Some(c) = cursor {
            params.push(format!("cursor={}", c));
        }
        if let Some(pp) = per_page {
            params.push(format!("per_page={}", pp));
        }
        if !params.is_empty() {
            path.push('?');
            path.push_str(&params.join("&"));
        }
        let resp = self.get(&path)?;
        self.parse_response(resp)
    }

    /// Fetch a code-run by ID (used to poll for asynchronous results).
    pub fn get_code_run(&self, id: i32) -> ClientResult<CodeRunResponse> {
        let resp = self.get(&format!("/api/v1/code-runs/{}", id))?;
        self.parse_response(resp)
    }

    /// Server requires 1-10 custom test cases.
    pub fn run_contest_code(
        &self,
        contest_id: ContestId,
        problem_id: ProblemId,
        files: Vec<SubmissionFileDto>,
        language: &str,
        custom_test_cases: Vec<CustomTestCaseInput>,
    ) -> ClientResult<CodeRunResponse> {
        let body = RunCodeRequest {
            files,
            language: language.to_string(),
            custom_test_cases,
        };
        let resp = self.post(
            &format!(
                "/api/v1/contests/{}/problems/{}/code-runs",
                contest_id, problem_id
            ),
            &body,
        )?;
        self.parse_response(resp)
    }

    /// Standalone problem, outside any contest.
    pub fn run_code(
        &self,
        problem_id: ProblemId,
        files: Vec<SubmissionFileDto>,
        language: &str,
        custom_test_cases: Vec<CustomTestCaseInput>,
    ) -> ClientResult<CodeRunResponse> {
        let body = RunCodeRequest {
            files,
            language: language.to_string(),
            custom_test_cases,
        };
        let resp = self.post(&format!("/api/v1/problems/{}/code-runs", problem_id), &body)?;
        self.parse_response(resp)
    }
}

/// Exchange a freshly obtained access token (device flow, browser callback or
/// password login) for a new access token plus a refresh token, and save the
/// pair to `credentials.json`. Nothing is saved unless both tokens were issued.
pub fn persist_session(server: &ServerUrl, access_token: &str) -> anyhow::Result<()> {
    persist_session_in(&CredentialsFile::default_location(), server, access_token)
}

/// [`persist_session`] into `store`: a tool that keeps its own sign-in apart
/// from the person's (a service signed in for a contest day) saves it in a
/// file of its own.
pub fn persist_session_in(
    store: &CredentialsFile,
    server: &ServerUrl,
    access_token: &str,
) -> anyhow::Result<()> {
    let client = Client::new(Session::explicit(server.clone(), access_token.to_string()));
    let issued = client
        .issue_cli_token()
        .context("Failed to obtain a refresh token")?;
    store
        .lock()?
        .save_login(
            server,
            &StoredTokens {
                token: issued.token,
                refresh_token: issued.refresh_token,
            },
        )
        .context("Failed to save credentials")
}

/// Classify a failed refresh. Only the server saying the token is invalid
/// (401, or a token error code) ends the session; any other answer (a rate
/// limit, a proxy's 403/404, a server failure) says nothing about the refresh
/// token, so the session waits and retries.
fn refused_or_unreachable(
    status: u16,
    error: ApiError,
    retry_after: Option<std::time::Duration>,
) -> Exchange {
    if status == 401 || error.rejects_token() {
        Exchange::Refused
    } else {
        Exchange::Unreachable {
            cause: error.to_string(),
            retry_after,
        }
    }
}

/// The server's `Retry-After`, in seconds (the server never sends the
/// HTTP-date form).
fn retry_after(resp: &Response) -> Option<std::time::Duration> {
    resp.headers()
        .get(http::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(std::time::Duration::from_secs)
}

/// A request the server answered with a non-2xx status. `code` is the
/// machine-readable [`ErrorBody::code`] (an API contract); callers match on it
/// instead of on the human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl ApiError {
    /// The server's codes for a missing or invalid token.
    pub const TOKEN_CODES: [&'static str; 2] = ["TOKEN_MISSING", "TOKEN_INVALID"];

    /// Whether the server refused the credentials themselves.
    pub fn rejects_token(&self) -> bool {
        Self::TOKEN_CODES.contains(&self.code.as_str())
    }

    /// The `code` of a body that is not an [`ErrorBody`] (a proxy page, an
    /// empty body).
    pub const UNSTRUCTURED: &'static str = "UNSTRUCTURED";

    fn from_response(resp: http::Response<ureq::Body>) -> Self {
        let status = resp.status().as_u16();
        let text = resp.into_body().read_to_string().unwrap_or_default();
        match serde_json::from_str::<ErrorBody>(&text) {
            Ok(body) => Self {
                status,
                code: body.code,
                message: body.message,
            },
            Err(_) => Self {
                status,
                code: Self::UNSTRUCTURED.to_string(),
                message: text,
            },
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.code.as_str() {
            _ if self.rejects_token() => {
                // The server's message is a phrase that may lack its stop.
                let message = self.message.trim_end();
                let stop = if message.ends_with(['.', '!', '?']) {
                    ""
                } else {
                    "."
                };
                write!(
                    f,
                    "{message}{stop} Run `broccoli login` to re-authenticate."
                )
            }
            Self::UNSTRUCTURED if self.message.is_empty() => {
                write!(f, "Server returned {}", self.status)
            }
            Self::UNSTRUCTURED => write!(f, "Server returned {}: {}", self.status, self.message),
            _ => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for ApiError {}

/// Body of `POST /auth/device-token`: `token` once the device is authorized,
/// otherwise an RFC 8628 `error`.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct PollResponse {
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use super::*;

    const SERVER_DATE: &str = "Tue, 01 Jan 2030 10:00:00 GMT";

    /// A server that answers one request with `status` and returns the
    /// request line and headers it received.
    fn answer_once(status: &str) -> (ServerUrl, std::thread::JoinHandle<Vec<String>>) {
        answer_once_with(status, "")
    }

    /// A server that answers one request with `status` and the JSON `body`.
    fn answer_once_with(
        status: &str,
        body: &str,
    ) -> (ServerUrl, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url: ServerUrl = format!("http://{}", listener.local_addr().unwrap())
            .parse()
            .unwrap();
        let status = status.to_string();
        let body = body.to_string();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim_end().to_string();
                if line.is_empty() {
                    break;
                }
                head.push(line);
            }
            let mut stream = stream;
            write!(
                stream,
                "HTTP/1.1 {status}\r\nDate: {SERVER_DATE}\r\nContent-Length: {}\r\n\
                 Content-Type: application/json\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            head
        });
        (url, handle)
    }

    /// A server that answers each request in turn with the next of
    /// `answers` (status, JSON body) and returns every request's headers.
    fn answer_each(
        answers: &[(&str, &str)],
    ) -> (ServerUrl, std::thread::JoinHandle<Vec<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url: ServerUrl = format!("http://{}", listener.local_addr().unwrap())
            .parse()
            .unwrap();
        let answers: Vec<(String, String)> = answers
            .iter()
            .map(|(s, b)| (s.to_string(), b.to_string()))
            .collect();
        let handle = std::thread::spawn(move || {
            let mut heads = Vec::new();
            for (status, body) in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = Vec::new();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let line = line.trim_end().to_string();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                    head.push(line);
                }
                let mut request_body = vec![0u8; length];
                std::io::Read::read_exact(&mut reader, &mut request_body).unwrap();
                let mut stream = stream;
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nDate: {SERVER_DATE}\r\nContent-Length: {}\r\n\
                     Content-Type: application/json\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                heads.push(head);
            }
            heads
        });
        (url, handle)
    }

    fn key_of(head: &[String]) -> Option<String> {
        head.iter().find_map(|h| {
            let (name, value) = h.split_once(':')?;
            name.eq_ignore_ascii_case("idempotency-key")
                .then(|| value.trim().to_string())
        })
    }

    /// A submission sent again after finding its first send still running
    /// carries the same key, so the server answers it once.
    #[test]
    fn a_submission_resent_carries_its_first_key() {
        let (url, server) = answer_each(&[
            (
                "409 Conflict",
                r#"{"code": "IDEMPOTENCY_KEY_IN_PROGRESS", "message": "still running"}"#,
            ),
            ("201 Created", "{}"),
        ]);
        let client = Client::new(Session::explicit(url, "token".into()));
        let resp = client
            .post_once(
                "/api/v1/problems/1/submissions",
                &serde_json::json!({"a": 1}),
            )
            .unwrap();
        assert_eq!(resp.status().as_u16(), 201);
        let heads = server.join().unwrap();
        assert_eq!(heads.len(), 2);
        let first = key_of(&heads[0]).expect("the first send carries a key");
        assert_eq!(key_of(&heads[1]).as_deref(), Some(first.as_str()));
        assert_eq!(first.len(), 32);
    }

    /// A proxy's 502 never reached the server's answer: the submission is
    /// sent again with its key.
    #[test]
    fn a_submission_a_proxy_dropped_is_resent() {
        let (url, server) = answer_each(&[("502 Bad Gateway", ""), ("201 Created", "{}")]);
        let client = Client::new(Session::explicit(url, "token".into()));
        let resp = client
            .post_once("/api/v1/problems/1/submissions", &serde_json::json!({}))
            .unwrap();
        assert_eq!(resp.status().as_u16(), 201);
        let heads = server.join().unwrap();
        assert_eq!(key_of(&heads[0]), key_of(&heads[1]));
    }

    /// Any other refusal is the answer: nothing is sent again.
    #[test]
    fn a_refused_submission_is_not_resent() {
        let (url, server) = answer_each(&[(
            "409 Conflict",
            r#"{"code": "IDEMPOTENCY_OUTCOME_UNKNOWN", "message": "check first"}"#,
        )]);
        let client = Client::new(Session::explicit(url, "token".into()));
        let err = client
            .post_once("/api/v1/problems/1/submissions", &serde_json::json!({}))
            .unwrap_err();
        assert!(
            matches!(&err, ClientError::Api(e) if e.code == "IDEMPOTENCY_OUTCOME_UNKNOWN"),
            "{err:?}"
        );
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[test]
    fn json_a_route_does_not_answer_is_unexpected_not_a_foreign_server() {
        let (url, server) = answer_once_with("200 OK", r#"{"data": [{"id": 1}]}"#);
        let err = Client::new(Session::explicit(url, "token".into()))
            .me()
            .unwrap_err();
        server.join().unwrap();
        assert!(
            matches!(&err, ClientError::UnexpectedAnswer { route, .. } if route == "/api/v1/auth/me"),
            "{err:?}"
        );
        assert!(err.to_string().contains("unexpected answer"), "{err}");

        let (url, server) = answer_once_with("200 OK", "<html>hello</html>");
        let err = Client::new(Session::explicit(url, "token".into()))
            .me()
            .unwrap_err();
        server.join().unwrap();
        assert!(matches!(err, ClientError::NotBroccoli { .. }), "{err:?}");
    }

    #[test]
    fn responses_set_the_server_clock() {
        let (url, server) = answer_once("204 No Content");
        let client = Client::anonymous(&url);
        assert_eq!(client.clock().now(), None);
        client.logout("refresh").unwrap();
        server.join().unwrap();
        let now = client.clock().now().unwrap();
        let date = chrono::DateTime::parse_from_rfc2822(SERVER_DATE).unwrap();
        assert!(
            now >= date && now < date + chrono::TimeDelta::seconds(5),
            "{now}"
        );
    }

    #[test]
    fn logout_presents_the_refresh_token_to_the_server() {
        let (url, server) = answer_once("204 No Content");
        Client::anonymous(&url).logout("refresh-abc").unwrap();
        let head = server.join().unwrap();
        assert_eq!(head[0], "POST /api/v1/auth/logout HTTP/1.1");
        assert!(
            head.iter()
                .any(|h| h.eq_ignore_ascii_case("cookie: broccoli_refresh=refresh-abc")),
            "{head:?}"
        );
    }

    #[test]
    fn a_session_renewed_after_a_refusal_saves_and_sends_the_new_pair() {
        let (url, server) = answer_once_with("200 OK", r#"{"token":"t1","refresh_token":"r1"}"#);
        let dir = tempfile::tempdir().unwrap();
        let store = CredentialsFile::at(dir.path().join("staff.json"));
        let first = StoredTokens {
            token: "t0".into(),
            refresh_token: "r0".into(),
        };
        store.lock().unwrap().save_login(&url, &first).unwrap();
        let client = Client::new(Session::stored(url.clone(), first, store.clone()));
        client.renew("t0").unwrap();
        assert_eq!(client.session().bearer().unwrap(), "t1");
        assert_eq!(store.read(&url).unwrap().refresh_token, "r1");
        let head = server.join().unwrap();
        assert_eq!(head[0], "POST /api/v1/auth/cli-refresh HTTP/1.1");
    }

    #[test]
    fn a_refused_renewal_ends_the_session() {
        let (url, server) = answer_once_with(
            "401 Unauthorized",
            r#"{"code":"TOKEN_INVALID","message":"Invalid or expired token"}"#,
        );
        let dir = tempfile::tempdir().unwrap();
        let store = CredentialsFile::at(dir.path().join("staff.json"));
        let first = StoredTokens {
            token: "t0".into(),
            refresh_token: "r0".into(),
        };
        store.lock().unwrap().save_login(&url, &first).unwrap();
        let client = Client::new(Session::stored(url, first, store));
        assert!(matches!(client.renew("t0"), Err(SessionError::Rejected)));
        server.join().unwrap();
    }

    #[test]
    fn a_request_that_cannot_be_built_is_not_reported_as_unreachable() {
        let url: ServerUrl = "http://127.0.0.1:9".parse().unwrap();
        let client = Client::new(Session::explicit(url, "token".into()));
        let err = client.get("/api/v1/contests/Spring Round").unwrap_err();
        assert!(matches!(err, ClientError::InvalidRequest { .. }), "{err}");
    }

    fn error(status: u16, code: &str) -> ApiError {
        ApiError {
            status,
            code: code.into(),
            message: String::new(),
        }
    }

    #[test]
    fn a_rejected_token_reads_as_whole_sentences() {
        let rejected = ApiError {
            status: 401,
            code: "TOKEN_INVALID".into(),
            message: "Invalid or expired token".into(),
        };
        assert_eq!(
            rejected.to_string(),
            "Invalid or expired token. Run `broccoli login` to re-authenticate."
        );
        let punctuated = ApiError {
            message: "Invalid or expired token.".into(),
            ..rejected
        };
        assert_eq!(
            punctuated.to_string(),
            "Invalid or expired token. Run `broccoli login` to re-authenticate."
        );
    }

    #[test]
    fn only_token_rejections_end_the_session() {
        assert!(matches!(
            refused_or_unreachable(401, error(401, "TOKEN_INVALID"), None),
            Exchange::Refused
        ));
        assert!(matches!(
            refused_or_unreachable(400, error(400, "TOKEN_INVALID"), None),
            Exchange::Refused
        ));
        for status in [403, 404, 429, 502] {
            assert!(matches!(
                refused_or_unreachable(status, error(status, ApiError::UNSTRUCTURED), None),
                Exchange::Unreachable { .. }
            ));
        }
    }
}

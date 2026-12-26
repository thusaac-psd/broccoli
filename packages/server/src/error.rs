use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use axum_typed_multipart::TypedMultipartError;
pub use broccoli_api_types::error::{ErrorBody, HostCode};
use common::storage::StorageError;
use plugin_core::error::{AssetError, PluginError};
use sea_orm::DbErr;

/// `Retry-After` for [`AppError::ContestTypeUnavailable`]: about one plugin
/// reconcile interval, after which this replica may have loaded the plugin.
const CONTEST_TYPE_RETRY_AFTER_SECS: u64 = 5;

/// `Retry-After` for [`AppError::PluginUnavailable`]: a plugin call that
/// could not run in time has nothing to wait for but load to drop, which a
/// couple of seconds usually sees.
pub const PLUGIN_RETRY_AFTER_SECS: u64 = 2;

/// The `Retry-After` of a `PLUGIN_DISABLED` or `CONTEST_TYPE_DISABLED`
/// answer. What needs a disabled plugin is parked, not failed, and serves
/// again once an administrator enables it; that is an operator's change, so
/// a client asks again at this pace rather than a plugin call's.
pub const DISABLED_RETRY_AFTER_SECS: u64 = 30;

/// The `Retry-After` of a `PLUGIN_NOT_LOADED_HERE` answer: how long the
/// shipped gateways take to stop sending this replica's browsers here once
/// its readiness fails (two failed checks five seconds apart), after which
/// the retry lands on a replica that serves the plugin.
pub const NOT_LOADED_HERE_RETRY_AFTER_SECS: u64 = 10;
/// `Retry-After` for [`AppError::PluginOutdatedHere`]: a server loads a
/// plugin's published version on its next reconcile, within seconds.
pub const OUTDATED_RETRY_AFTER_SECS: u64 = 5;

/// The `Retry-After` of a `STORAGE_UNAVAILABLE` answer.
pub const STORAGE_RETRY_AFTER_SECS: u64 = 5;

/// Why the host refused a submission its contest plugin admitted. Each is a
/// 409: the client refreshes what it shows and sends again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionRefused {
    /// The admission's submission slot changed or holds another submission.
    SlotInFlight,
    /// The plugin storage the admission was checked against changed.
    StateChanged,
    /// The admission's arrival window closed before the insert.
    TooLate,
}

impl AdmissionRefused {
    fn code_and_message(self) -> (HostCode, &'static str) {
        match self {
            Self::SlotInFlight => (
                HostCode::SubmissionInFlight,
                "Submission slot changed; refresh and retry.",
            ),
            Self::StateChanged => (
                HostCode::SubmissionStateChanged,
                "Admission state changed; refresh and retry.",
            ),
            Self::TooLate => (
                HostCode::SubmissionTooLate,
                "Submission admission window has closed.",
            ),
        }
    }
}

/// The `Retry-After` of a `DATABASE_UNAVAILABLE` answer. While the database
/// is unreachable a request is refused at once and one probe at a time looks
/// for it, so a client that retries this often costs next to nothing and is
/// served again soon after a probe finds the database back.
pub const DATABASE_RETRY_AFTER_SECS: u64 = 5;

/// The `Retry-After` of a `DATABASE_BUSY` answer: every pooled connection was
/// in use for the whole acquire timeout, and statements finish and free one
/// within moments.
pub const DATABASE_BUSY_RETRY_AFTER_SECS: u64 = 2;

/// The `Retry-After` of a `QUEUE_UNAVAILABLE` answer: about one Redis
/// command timeout, after which a queue that came back serves again.
pub const QUEUE_RETRY_AFTER_SECS: u64 = common::redis_conn::COMMAND_TIMEOUT.as_secs();

/// How long a page waits before asking for its live stream again while live
/// updates are off: an admin turns them on rarely, and every page of a
/// contest asks.
pub const LIVE_UPDATES_OFF_RETRY_AFTER_SECS: u64 = 600;

#[derive(Debug)]
pub enum AppError {
    Validation(String),
    /// A plugin config that breaks its namespace's schema, with each broken
    /// field.
    InvalidConfig(Vec<plugin_core::config_schema::FieldError>),
    /// The plugin is not installed, declares no such config namespace, or
    /// does not allow it at the requested scope.
    ConfigNamespaceNotFound(String),
    /// A change to a problem's test data that would leave these stored
    /// configs with something wrong their plugins report; nothing was changed.
    ConfigWouldBreak(Vec<broccoli_api_types::plugin::IncompatibleConfig>),
    PayloadTooLarge(String),
    TokenMissing,
    TokenInvalid,
    /// A broadcast key that is malformed, unknown or revoked.
    BroadcastKeyInvalid,
    InvalidCredentials,
    PermissionDenied,
    /// The caller may see a public contest but has not registered for it, so
    /// may not act in it (submit, run code) until they do.
    ContestNotRegistered,
    /// The contest is paused: nobody acts in it until it resumes.
    ContestPaused,
    /// A pause asked for while the contest is already paused.
    ContestAlreadyPaused,
    /// A resume asked for while the contest is not paused.
    ContestNotPaused,
    /// A pause asked for while the contest is not running.
    ContestNotRunning,
    /// A pause asked for in a contest whose type keeps its own time and does
    /// not follow the contest clock.
    ContestClockUnsupported,
    /// A late starter acting before their own start.
    ContestTimeNotStarted,
    /// A contestant reading or acting in a contest before it starts.
    ContestNotStarted,
    /// A contestant acting after the contest, or their own window, ended.
    ContestEnded,
    /// A contestant leaving a contest that has started.
    ContestAlreadyStarted,
    /// The registration to remove holds a disqualification.
    ParticipantDisqualified,
    /// A start offset change for a participant who already submitted or ran
    /// code in the contest.
    StartOffsetAfterActivity,
    /// A change to a contestant's time after the contest ended for everyone.
    TimeAdjustmentAfterEnd,
    /// A contestant paused alone acting before they are resumed.
    ParticipantPaused,
    /// A pause asked for a contestant already paused.
    ParticipantAlreadyPaused,
    /// A resume asked for a contestant who is not paused.
    ParticipantNotPaused,
    /// A pause asked for a contestant whose own time is not running.
    ParticipantNotRunning,
    /// The server running an import job stopped before it finished
    /// (`services::import_job`).
    ImportInterrupted,
    NotFound(String),
    /// The record exists, but storage holds none of the content it names
    /// (`StorageError::NotFound`): the data is lost, not the record.
    ContentMissing(String),
    MethodNotAllowed,
    Conflict(String),
    /// The usernames an active account already holds (case-insensitively).
    /// Empty when the database refused a write without saying which.
    UsernameTaken(Vec<String>),
    /// `POST /auth/register` while self-registration is closed.
    RegistrationClosed,
    /// An upload meant to add a new plugin, but one with its id exists.
    PluginExists(String),
    /// Enabling a language pack for a locale another enabled pack provides.
    LanguagePackTaken {
        locale: String,
        plugin_id: String,
    },
    PluginNotReady(String),
    /// A valid plugin archive whose plugin failed to load or initialize on
    /// the serving replica; nothing was published.
    PluginLoadFailed(String),
    /// Plugin uploads are switched off on this server
    /// (`plugin.uploads_enabled`).
    PluginUploadDisabled,
    RateLimited {
        retry_after: u64,
    },
    /// The serving replica has no handler for this contest type right now
    /// (its plugin is still loading, or failed to load, here). Retryable: the
    /// load balancer will likely route the retry to a replica that has it.
    ContestTypeUnavailable(String),
    /// The contest already has a submission, so its contest type is fixed.
    ContestTypeLocked,
    /// The contest has started and has a submission, a code run or a pause,
    /// so its start time is fixed.
    ContestStartLocked,
    /// Problem `.0`'s stored submission format does not parse
    /// ([`crate::entity::problem::BrokenSubmissionFormat`]).
    SubmissionFormatBroken(i32),
    /// Plugin `plugin_id`, the first provider of `contest_type`, and every
    /// other one are disabled fleet-wide. The work waits parked; a client asks again after
    /// [`DISABLED_RETRY_AFTER_SECS`], since it serves once an admin enables
    /// the plugin.
    ContestTypeDisabled {
        contest_type: String,
        plugin_id: String,
    },
    /// A practice submission (outside any contest) under a contest type that
    /// judges only contests: its provider's manifest does not declare it in
    /// `practice_contest_types`.
    PracticeNotJudged(String),
    /// The judgement to apply was judged against inputs its problem has
    /// changed since; `force=true` applies it anyway.
    JudgedOnOtherInputs,
    /// Server is overloaded; client should retry after the given duration.
    /// Distinct from `RateLimited` (429): 429 means "your client is too fast",
    /// 503 means "the system as a whole is past capacity". Used for
    /// durable-queue depth backpressure.
    Overloaded {
        retry_after: u64,
    },
    /// This server's password checks are too far behind to check a sign-in
    /// within its budget (`utils::hash::SIGN_IN_WAIT_BUDGET`); the client
    /// retries after `retry_after` seconds. Nothing was checked or counted.
    SignInBusy {
        retry_after: u64,
    },
    /// A plugin the request needs could not answer before the request's
    /// deadline: this server is too busy right now. Never a decision about
    /// the request; the client retries after [`PLUGIN_RETRY_AFTER_SECS`].
    PluginUnavailable,
    /// What the request needs is provided by plugin `id`, which an
    /// administrator disabled. A client asks again after
    /// [`DISABLED_RETRY_AFTER_SECS`]: it serves once the plugin is enabled.
    PluginDisabled(String),
    /// What the request needs is provided by plugin `id`, enabled and loaded
    /// on no live replica (it failed to load everywhere, or the fleet is
    /// reloading it). A client asks again after [`DISABLED_RETRY_AFTER_SECS`]:
    /// it serves once a replica loads the plugin.
    PluginNotLoaded(String),
    /// What the request needs is provided by plugin `id`, enabled and served
    /// only by live replicas that are not ready, so the gateway sends no
    /// browser there. A client asks again after
    /// [`DISABLED_RETRY_AFTER_SECS`]: it serves once one of them is ready.
    PluginServedUnready(String),
    /// What the request needs is provided by plugin `id`, enabled and served
    /// by another live replica but not loaded on this one. A client asks
    /// again after [`NOT_LOADED_HERE_RETRY_AFTER_SECS`], by when the gateway
    /// sends it to a replica that serves the plugin.
    PluginNotLoadedHere(String),
    /// This server does not run plugin `id` at the version the fleet
    /// published, so it writes none of its configs. A client asks again
    /// after [`OUTDATED_RETRY_AFTER_SECS`]: the server reconciles its
    /// plugins within seconds.
    PluginOutdatedHere(String),
    /// Blob storage did not answer through its retries: an outage, retried
    /// by the client after [`STORAGE_RETRY_AFTER_SECS`].
    StorageUnavailable,
    /// A plugin failed what the request needed of it (its call failed, its
    /// route answered a server error): `what` happened, with `text` the
    /// plugin gave. Answered as an internal error, which says nothing of the
    /// plugin's text; the text is logged as a host line about the plugin
    /// (`plugin_core::guest_log::about`), never as the host's own error.
    PluginFailed(PluginFailure),
    /// A plugin refused the request (a route's client error or a hook's
    /// rejection), confined to the plugin's namespace.
    PluginRefusal(crate::services::plugin_output::PluginRefusal),
    /// The host refused a submission its contest plugin admitted: what the
    /// admission was checked against changed before the insert.
    AdmissionRefused(AdmissionRefused),
    /// The database cannot be reached or cannot serve connections
    /// ([`common::db::is_outage`]): an outage, retried by the client after
    /// [`DATABASE_RETRY_AFTER_SECS`].
    DatabaseUnavailable,
    /// The database answers, but every pooled connection was in use for the
    /// whole acquire timeout ([`common::db::Outage::Busy`]): the server is
    /// saturated, not cut off, and is retried after
    /// [`DATABASE_BUSY_RETRY_AFTER_SECS`].
    DatabaseBusy,
    /// The message queue (Redis) cannot be reached
    /// ([`common::redis_conn::is_outage`]): an outage, retried by the client
    /// after [`QUEUE_RETRY_AFTER_SECS`].
    QueueUnavailable,
    /// Live updates are off (`services::live_events`); the page polls and
    /// asks again after [`LIVE_UPDATES_OFF_RETRY_AFTER_SECS`].
    LiveUpdatesOff,
    IdempotencyKeyInProgress,
    IdempotencyKeyMismatch(String),
    /// Idempotent response was too large to cache and cannot be replayed.
    IdempotencyResponseTooLarge,
    /// Idempotent response carried credentials (`Cache-Control: no-store`),
    /// so only its completion was recorded and it cannot be replayed.
    IdempotencyResponseNotStored,
    /// The original request's handler ran but failed or was cancelled, so it
    /// may have committed; the key is never reused for a re-execution.
    IdempotencyOutcomeUnknown,
    Internal(String),
}

impl AppError {
    /// One record of a bulk action refused: its code and message, which the
    /// action reports while it carries on with the rest. The server's own
    /// failure (an outage, a 5xx) refuses no record: it is returned as is
    /// and fails the whole action, so the caller sees the outage rather than
    /// every record refused.
    pub(crate) fn into_refusal(self) -> Result<(String, String), AppError> {
        match self {
            AppError::DatabaseUnavailable
            | AppError::DatabaseBusy
            | AppError::QueueUnavailable
            | AppError::StorageUnavailable
            | AppError::Internal(_) => Err(self),
            other => {
                let (status, body) = other.status_and_body();
                if status.is_server_error() {
                    Err(AppError::Internal(body.message))
                } else {
                    Ok((body.code, body.message))
                }
            }
        }
    }

    pub(crate) fn status_and_body(self) -> (StatusCode, ErrorBody) {
        let simple = |code: HostCode, message: String| ErrorBody {
            code: code.as_str().into(),
            message,
            details: None,
        };
        // A plugin the request needs keeps it from being served: the plugin
        // is named in the details, so a client says it in the user's
        // language.
        let naming_plugin = |code: HostCode, message: String, plugin_id: String| ErrorBody {
            code: code.as_str().into(),
            message,
            details: Some(serde_json::json!({ "plugin_id": plugin_id })),
        };

        match self {
            AppError::Validation(msg) => (
                StatusCode::BAD_REQUEST,
                simple(HostCode::ValidationError, msg),
            ),
            AppError::InvalidConfig(fields) => (
                StatusCode::BAD_REQUEST,
                ErrorBody {
                    code: HostCode::ValidationError.as_str().into(),
                    message: format!(
                        "Config refused: {}",
                        plugin_core::config_schema::describe(&fields)
                    ),
                    details: Some(serde_json::json!({ "fields": fields })),
                },
            ),
            AppError::ConfigNamespaceNotFound(msg) => (
                StatusCode::NOT_FOUND,
                simple(HostCode::ConfigNamespaceNotFound, msg),
            ),
            AppError::ConfigWouldBreak(issues) => (
                StatusCode::CONFLICT,
                ErrorBody {
                    code: HostCode::ConfigWouldBreak.as_str().into(),
                    message: format!(
                        "The change would leave {} stored config(s) with something wrong their plugins report; \
                         send it again with force=true to make it anyway",
                        issues.len()
                    ),
                    details: Some(serde_json::json!({ "issues": issues })),
                },
            ),
            AppError::JudgedOnOtherInputs => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::JudgedOnOtherInputs,
                    "The judgement was judged against inputs the problem has changed since \
                     (its test data, limits, checker or other files); send it again with \
                     force=true to apply it anyway"
                        .to_string(),
                ),
            ),
            AppError::PayloadTooLarge(msg) => (
                StatusCode::PAYLOAD_TOO_LARGE,
                simple(HostCode::PayloadTooLarge, msg),
            ),
            AppError::TokenMissing => (
                StatusCode::UNAUTHORIZED,
                simple(HostCode::TokenMissing, "Authentication required".into()),
            ),
            AppError::TokenInvalid => (
                StatusCode::UNAUTHORIZED,
                simple(HostCode::TokenInvalid, "Invalid or expired token".into()),
            ),
            AppError::BroadcastKeyInvalid => (
                StatusCode::UNAUTHORIZED,
                simple(
                    HostCode::BroadcastKeyInvalid,
                    "Invalid or revoked broadcast key".into(),
                ),
            ),
            AppError::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                simple(
                    HostCode::InvalidCredentials,
                    "Invalid username or password".into(),
                ),
            ),
            AppError::PermissionDenied => (
                StatusCode::FORBIDDEN,
                simple(
                    HostCode::PermissionDenied,
                    "Insufficient permissions".into(),
                ),
            ),
            AppError::ContestNotRegistered => (
                StatusCode::FORBIDDEN,
                simple(
                    HostCode::ContestNotRegistered,
                    "Register for this contest first".into(),
                ),
            ),
            AppError::ContestPaused => (
                StatusCode::CONFLICT,
                simple(HostCode::ContestPaused, "The contest is paused".into()),
            ),
            AppError::ContestAlreadyPaused => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ContestAlreadyPaused,
                    "The contest is already paused".into(),
                ),
            ),
            AppError::ContestClockUnsupported => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ContestClockUnsupported,
                    "This contest's type keeps its own time, so it cannot be paused".into(),
                ),
            ),
            AppError::ContestTimeNotStarted => (
                StatusCode::BAD_REQUEST,
                simple(
                    HostCode::ContestTimeNotStarted,
                    "Your contest time has not started yet".into(),
                ),
            ),
            AppError::ContestNotStarted => (
                StatusCode::BAD_REQUEST,
                simple(
                    HostCode::ContestNotStarted,
                    "Contest has not started yet".into(),
                ),
            ),
            AppError::ContestEnded => (
                StatusCode::BAD_REQUEST,
                simple(HostCode::ContestEnded, "Contest has already ended".into()),
            ),
            AppError::ParticipantDisqualified => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ParticipantDisqualified,
                    "This participant is disqualified. Reinstate them before removing them".into(),
                ),
            ),
            AppError::ContestAlreadyStarted => (
                StatusCode::BAD_REQUEST,
                simple(
                    HostCode::ContestAlreadyStarted,
                    "Contest has already started".into(),
                ),
            ),
            AppError::StartOffsetAfterActivity => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::StartOffsetAfterActivity,
                    "This participant has already submitted or run code, so their start cannot change".into(),
                ),
            ),
            AppError::TimeAdjustmentAfterEnd => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::TimeAdjustmentAfterEnd,
                    "The contest has ended for everyone, or this start would come after its end, so this contestant's time cannot change".into(),
                ),
            ),
            AppError::ParticipantPaused => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ParticipantPaused,
                    "An organizer has paused your contest time".into(),
                ),
            ),
            AppError::ParticipantAlreadyPaused => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ParticipantAlreadyPaused,
                    "This contestant is already paused".into(),
                ),
            ),
            AppError::ParticipantNotPaused => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ParticipantNotPaused,
                    "This contestant is not paused".into(),
                ),
            ),
            AppError::ParticipantNotRunning => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ParticipantNotRunning,
                    "This contestant's time is not running".into(),
                ),
            ),
            AppError::ImportInterrupted => (
                StatusCode::INTERNAL_SERVER_ERROR,
                simple(
                    HostCode::ImportInterrupted,
                    "The server running the import stopped before it finished".into(),
                ),
            ),
            AppError::ContestNotPaused => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ContestNotPaused,
                    "The contest is not paused".into(),
                ),
            ),
            AppError::ContestNotRunning => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ContestNotRunning,
                    "Only a running contest can be paused".into(),
                ),
            ),
            AppError::NotFound(msg) => (StatusCode::NOT_FOUND, simple(HostCode::NotFound, msg)),
            AppError::ContentMissing(msg) => {
                (StatusCode::NOT_FOUND, simple(HostCode::ContentMissing, msg))
            }
            AppError::MethodNotAllowed => (
                StatusCode::METHOD_NOT_ALLOWED,
                simple(
                    HostCode::MethodNotAllowed,
                    "HTTP method not allowed for this endpoint".into(),
                ),
            ),
            AppError::Conflict(msg) => (StatusCode::CONFLICT, simple(HostCode::Conflict, msg)),
            AppError::RegistrationClosed => (
                StatusCode::FORBIDDEN,
                simple(
                    HostCode::RegistrationClosed,
                    "Self-registration is closed; ask the organisers for an account".into(),
                ),
            ),
            AppError::UsernameTaken(usernames) => {
                let message = match usernames.as_slice() {
                    [] => "Username is already taken".to_string(),
                    [one] => format!("Username '{one}' is already taken"),
                    many => format!("Usernames already taken: {}", many.join(", ")),
                };
                let details =
                    (!usernames.is_empty()).then(|| serde_json::json!({ "usernames": usernames }));
                (
                    StatusCode::CONFLICT,
                    ErrorBody {
                        code: HostCode::UsernameTaken.as_str().into(),
                        message,
                        details,
                    },
                )
            }
            AppError::LanguagePackTaken { locale, plugin_id } => (
                StatusCode::CONFLICT,
                ErrorBody {
                    code: HostCode::LanguagePackTaken.as_str().into(),
                    message: format!(
                        "The language pack '{plugin_id}' already provides '{locale}'; disable it first"
                    ),
                    details: Some(serde_json::json!({ "locale": locale, "plugin_id": plugin_id })),
                },
            ),
            AppError::PluginExists(id) => (
                StatusCode::CONFLICT,
                naming_plugin(
                    HostCode::PluginExists,
                    format!("Plugin '{id}' already exists; upload it as a replacement instead"),
                    id,
                ),
            ),
            AppError::PluginNotReady(msg) => (
                StatusCode::BAD_REQUEST,
                simple(HostCode::PluginNotReady, msg),
            ),
            AppError::PluginLoadFailed(msg) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                simple(HostCode::PluginLoadFailed, msg),
            ),
            AppError::PluginUploadDisabled => (
                StatusCode::FORBIDDEN,
                simple(
                    HostCode::PluginUploadDisabled,
                    "Plugin uploads are disabled on this server".into(),
                ),
            ),
            AppError::RateLimited { retry_after } => (
                StatusCode::TOO_MANY_REQUESTS,
                simple(
                    HostCode::RateLimited,
                    format!("Rate limit exceeded. Try again in {} seconds", retry_after),
                ),
            ),
            AppError::SubmissionFormatBroken(id) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                simple(
                    HostCode::SubmissionFormatBroken,
                    format!("Problem {id}'s stored submission format does not parse"),
                ),
            ),
            AppError::PracticeNotJudged(contest_type) => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::PracticeNotJudged,
                    format!(
                        "'{contest_type}' judges only contest submissions: this problem takes \
                         no practice submission"
                    ),
                ),
            ),
            AppError::ContestTypeLocked => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ContestTypeLocked,
                    "The contest type cannot change once the contest has a submission".into(),
                ),
            ),
            AppError::ContestStartLocked => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::ContestStartLocked,
                    "The start time cannot change once the contest has started and has a \
                     submission, a code run or a pause; pause the contest instead"
                        .into(),
                ),
            ),
            AppError::ContestTypeUnavailable(contest_type) => (
                StatusCode::SERVICE_UNAVAILABLE,
                simple(
                    HostCode::ContestTypeUnavailable,
                    format!(
                        "This server cannot accept '{contest_type}' submissions right now; \
                         retry in {CONTEST_TYPE_RETRY_AFTER_SECS} seconds"
                    ),
                ),
            ),
            AppError::ContestTypeDisabled {
                contest_type,
                plugin_id,
            } => (
                StatusCode::SERVICE_UNAVAILABLE,
                naming_plugin(
                    HostCode::ContestTypeDisabled,
                    format!(
                        "'{contest_type}' submissions are closed: the plugin '{plugin_id}' that \
                         judges them is disabled"
                    ),
                    plugin_id,
                ),
            ),
            AppError::Overloaded { retry_after } => (
                StatusCode::SERVICE_UNAVAILABLE,
                simple(
                    HostCode::QueueOverloaded,
                    format!(
                        "Server is temporarily overloaded; retry in {} seconds",
                        retry_after
                    ),
                ),
            ),
            AppError::SignInBusy { retry_after } => (
                StatusCode::SERVICE_UNAVAILABLE,
                simple(
                    HostCode::SignInBusy,
                    format!("Too many sign-ins at once; retry in {retry_after} seconds"),
                ),
            ),
            AppError::PluginUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                simple(
                    HostCode::PluginUnavailable,
                    format!(
                        "A plugin this request needs is busy; retry in \
                         {PLUGIN_RETRY_AFTER_SECS} seconds"
                    ),
                ),
            ),
            AppError::PluginDisabled(plugin_id) => (
                StatusCode::SERVICE_UNAVAILABLE,
                naming_plugin(
                    HostCode::PluginDisabled,
                    format!(
                        "The plugin '{plugin_id}' is disabled, so what it provides is \
                         unavailable until an administrator enables it"
                    ),
                    plugin_id,
                ),
            ),
            AppError::PluginNotLoaded(plugin_id) => (
                StatusCode::SERVICE_UNAVAILABLE,
                naming_plugin(
                    HostCode::PluginNotLoaded,
                    format!(
                        "The plugin '{plugin_id}' is loaded on no server, so what it provides \
                         is unavailable until one loads it"
                    ),
                    plugin_id,
                ),
            ),
            AppError::PluginServedUnready(plugin_id) => (
                StatusCode::SERVICE_UNAVAILABLE,
                naming_plugin(
                    HostCode::PluginServedUnready,
                    format!(
                        "The plugin '{plugin_id}' is loaded only on servers that are not ready, \
                         so what it provides is unavailable until one of them is ready"
                    ),
                    plugin_id,
                ),
            ),
            AppError::PluginNotLoadedHere(plugin_id) => (
                StatusCode::SERVICE_UNAVAILABLE,
                naming_plugin(
                    HostCode::PluginNotLoadedHere,
                    format!(
                        "The plugin '{plugin_id}' is not loaded on this server; another server \
                         serves it. Try again in a moment, on a server that serves it"
                    ),
                    plugin_id,
                ),
            ),
            AppError::PluginOutdatedHere(plugin_id) => (
                StatusCode::SERVICE_UNAVAILABLE,
                naming_plugin(
                    HostCode::PluginOutdatedHere,
                    format!(
                        "This server does not run the published version of the plugin \
                         '{plugin_id}' yet, so it writes none of its configs until it does"
                    ),
                    plugin_id,
                ),
            ),
            AppError::StorageUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                simple(
                    HostCode::StorageUnavailable,
                    format!(
                        "File storage is not answering; retry in {STORAGE_RETRY_AFTER_SECS} seconds"
                    ),
                ),
            ),
            AppError::DatabaseUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                simple(
                    HostCode::DatabaseUnavailable,
                    format!(
                        "The server's database is not answering; retry in \
                         {DATABASE_RETRY_AFTER_SECS} seconds"
                    ),
                ),
            ),
            AppError::DatabaseBusy => (
                StatusCode::SERVICE_UNAVAILABLE,
                simple(
                    HostCode::DatabaseBusy,
                    format!(
                        "The server is busy; retry in {DATABASE_BUSY_RETRY_AFTER_SECS} seconds"
                    ),
                ),
            ),
            AppError::LiveUpdatesOff => (
                StatusCode::SERVICE_UNAVAILABLE,
                simple(
                    HostCode::LiveUpdatesOff,
                    "Live updates are off; poll instead".into(),
                ),
            ),
            AppError::QueueUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                simple(
                    HostCode::QueueUnavailable,
                    format!(
                        "The server's message queue is not answering; retry in \
                         {QUEUE_RETRY_AFTER_SECS} seconds"
                    ),
                ),
            ),
            AppError::PluginRefusal(refusal) => refusal.into_parts(),
            AppError::AdmissionRefused(refused) => {
                let (code, message) = refused.code_and_message();
                (StatusCode::CONFLICT, simple(code, message.into()))
            }
            AppError::IdempotencyKeyInProgress => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::IdempotencyKeyInProgress,
                    "A request with this idempotency key is already being processed".into(),
                ),
            ),
            AppError::IdempotencyKeyMismatch(msg) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                simple(HostCode::IdempotencyKeyMismatch, msg),
            ),
            AppError::IdempotencyResponseTooLarge => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::IdempotencyResponseTooLarge,
                    "Idempotent response too large to replay; original request \
                     succeeded but cannot be safely re-issued"
                        .into(),
                ),
            ),
            AppError::IdempotencyResponseNotStored => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::IdempotencyResponseNotStored,
                    "Idempotent response carries credentials and is never stored; \
                     original request succeeded but cannot be replayed"
                        .into(),
                ),
            ),
            AppError::IdempotencyOutcomeUnknown => (
                StatusCode::CONFLICT,
                simple(
                    HostCode::IdempotencyOutcomeUnknown,
                    "The original request with this idempotency key failed after it started \
                     and may have taken effect; check its result and retry with a new key"
                        .into(),
                ),
            ),
            AppError::PluginFailed(failure) => {
                failure.log();
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    simple(
                        HostCode::InternalError,
                        "An unexpected error occurred".into(),
                    ),
                )
            }
            AppError::Internal(detail) => {
                tracing::error!("Internal error: {}", detail);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    simple(
                        HostCode::InternalError,
                        "An unexpected error occurred".into(),
                    ),
                )
            }
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        // Both 429 (RateLimited) and 503 (Overloaded) carry a Retry-After
        // hint. The header semantics are identical (RFC 7231 §7.1.3); only
        // the status code differs in what's "tired" - the client (429) vs
        // the service as a whole (503).
        let retry_after = match &self {
            AppError::RateLimited { retry_after }
            | AppError::Overloaded { retry_after }
            | AppError::SignInBusy { retry_after } => Some(*retry_after),
            AppError::ContestTypeUnavailable(_) => Some(CONTEST_TYPE_RETRY_AFTER_SECS),
            AppError::PluginUnavailable => Some(PLUGIN_RETRY_AFTER_SECS),
            AppError::PluginDisabled(_)
            | AppError::PluginNotLoaded(_)
            | AppError::PluginServedUnready(_)
            | AppError::ContestTypeDisabled { .. } => Some(DISABLED_RETRY_AFTER_SECS),
            AppError::PluginNotLoadedHere(_) => Some(NOT_LOADED_HERE_RETRY_AFTER_SECS),
            AppError::PluginOutdatedHere(_) => Some(OUTDATED_RETRY_AFTER_SECS),
            AppError::StorageUnavailable => Some(STORAGE_RETRY_AFTER_SECS),
            AppError::DatabaseUnavailable => Some(DATABASE_RETRY_AFTER_SECS),
            AppError::DatabaseBusy => Some(DATABASE_BUSY_RETRY_AFTER_SECS),
            AppError::QueueUnavailable => Some(QUEUE_RETRY_AFTER_SECS),
            AppError::LiveUpdatesOff => Some(LIVE_UPDATES_OFF_RETRY_AFTER_SECS),
            _ => None,
        };

        let plugin_caused = matches!(self, AppError::PluginFailed(_));
        // Queue backpressure is checked before anything is written
        // (`enforce_queue_depth_admission`), so the answer proves the request
        // committed nothing.
        let nothing_committed = matches!(self, AppError::Overloaded { .. });
        let (status, body) = self.status_and_body();
        let code = HostCode::of(&body.code);
        let designed = code.is_some_and(HostCode::is_retryable);
        let infrastructure = code.filter(|c| c.is_infrastructure_down());

        let mut response = if let Some(seconds) = retry_after {
            (status, [("Retry-After", seconds.to_string())], Json(body)).into_response()
        } else {
            (status, Json(body)).into_response()
        };
        if plugin_caused {
            response.extensions_mut().insert(PluginCaused);
        }
        if designed {
            response.extensions_mut().insert(DesignedState);
        }
        if nothing_committed {
            response.extensions_mut().insert(NothingCommitted);
        }
        if let Some(code) = infrastructure {
            response.extensions_mut().insert(InfrastructureDown(code));
        }
        response
    }
}

/// Marks a response that answers a state the platform is designed to be in
/// for a while ([`HostCode::is_retryable`], or a replica's readiness probe
/// while it is not ready): retried after `Retry-After`, never the host
/// failing.
#[derive(Debug, Clone, Copy)]
pub struct DesignedState;

/// Marks a server error raised before the request wrote anything, so a retry
/// with the same idempotency key may run it again: the key is released, not
/// settled as an unknown outcome.
#[derive(Debug, Clone, Copy)]
pub struct NothingCommitted;

/// Marks a response a plugin's failure caused ([`AppError::PluginFailed`]),
/// which its own line about the plugin already logged.
#[derive(Debug, Clone, Copy)]
pub struct PluginCaused;

/// Whether `response` is a server error the host logs as its own: every 5xx
/// but one a plugin caused, so a plugin's failures (a route answering 500 a
/// contestant can call at will) log only under that plugin's budget, at
/// most as a warning, and one that answers a designed state
/// ([`DesignedState`]), which a gateway probing readiness or a client
/// retrying an outage asks for over and over.
pub fn is_host_failure<B>(response: &axum::http::Response<B>) -> bool {
    let extensions = response.extensions();
    response.status().is_server_error()
        && extensions.get::<PluginCaused>().is_none()
        && extensions.get::<DesignedState>().is_none()
}

/// Marks a designed-state answer that says infrastructure every request needs
/// is down ([`HostCode::is_infrastructure_down`]): the access log warns of it,
/// at most once a window for each code ([`OUTAGE_WARNINGS`]).
#[derive(Debug, Clone, Copy)]
pub struct InfrastructureDown(pub HostCode);

/// The infrastructure outage `response` answers, if it answers one
/// ([`InfrastructureDown`]).
pub fn infrastructure_down<B>(response: &axum::http::Response<B>) -> Option<HostCode> {
    response
        .extensions()
        .get::<InfrastructureDown>()
        .map(|down| down.0)
}

/// The access log's window for infrastructure outage warnings, one per
/// code ([`common::log_window`]).
pub static OUTAGE_WARNINGS: std::sync::LazyLock<common::log_window::Warnings<HostCode>> =
    std::sync::LazyLock::new(Default::default);

/// Whether `response` answers a designed state ([`DesignedState`]).
pub fn is_designed_state<B>(response: &axum::http::Response<B>) -> bool {
    response.extensions().get::<DesignedState>().is_some()
}

impl From<DbErr> for AppError {
    fn from(err: DbErr) -> Self {
        match common::db::outage(&err) {
            // The access log warns of the answer, once a window
            // (`InfrastructureDown`).
            Some(common::db::Outage::Lost) => {
                tracing::debug!("Database unavailable: {err}");
                AppError::DatabaseUnavailable
            }
            // A designed state: debug each time, a warning once a window.
            Some(common::db::Outage::Busy) => {
                common::db::log_failure("request", &err);
                AppError::DatabaseBusy
            }
            None => AppError::Internal(err.to_string()),
        }
    }
}

impl From<redis::RedisError> for AppError {
    fn from(err: redis::RedisError) -> Self {
        if common::redis_conn::is_outage(&err) {
            tracing::warn!("Message queue unavailable: {err}");
            AppError::QueueUnavailable
        } else {
            AppError::Internal(format!("Redis error: {err}"))
        }
    }
}

impl From<StorageError> for AppError {
    fn from(err: StorageError) -> Self {
        match err {
            StorageError::NotFound(_) => {
                tracing::warn!("Stored content is missing: {err}");
                AppError::ContentMissing("This content is missing from storage".into())
            }
            StorageError::SizeLimitExceeded { .. } => AppError::Validation(err.to_string()),
            StorageError::InvalidHash(_) => AppError::Validation(err.to_string()),
            StorageError::Io(_) => AppError::Internal(err.to_string()),
            StorageError::Backend(_) => AppError::Internal(err.to_string()),
            StorageError::Unavailable(_) => {
                tracing::warn!("{err}");
                AppError::StorageUnavailable
            }
        }
    }
}

impl From<PluginError> for AppError {
    fn from(err: PluginError) -> Self {
        match err {
            PluginError::NotFound(detail) => {
                tracing::warn!("Plugin not found: {detail}");
                AppError::NotFound(format!("Plugin '{detail}' not found"))
            }
            // A plugin installed and not loaded here (between loads, or
            // unloaded during the call) is out, never absent: where the
            // caller holds the lifecycle it says why by name
            // (`PluginLifecycle::outage`); here it is retried.
            PluginError::NotLoaded(detail) => {
                tracing::warn!("Plugin not loaded: {detail}");
                AppError::PluginUnavailable
            }
            PluginError::NoRuntime(_) => {
                tracing::warn!("Plugin not ready: {err}");
                AppError::PluginNotReady(err.to_string())
            }
            PluginError::Serialization(_) => AppError::Validation(err.to_string()),
            PluginError::Unavailable { .. }
            | PluginError::ShuttingDown
            | PluginError::InstanceBuild { .. } => {
                tracing::warn!("{err}");
                AppError::PluginUnavailable
            }
            // The database's outage, met inside the plugin's call: answered
            // as the database's, with its Retry-After.
            PluginError::DatabaseUnavailable { .. } => {
                tracing::warn!("{err}");
                AppError::DatabaseUnavailable
            }
            PluginError::DatabaseBusy { .. } => {
                tracing::warn!("{err}");
                AppError::DatabaseBusy
            }
            // The plugin's own SQL contention answers the client alike: the
            // server is busy, and serves again a moment later.
            PluginError::SqlBusy { .. } => {
                tracing::warn!("{err}");
                AppError::DatabaseBusy
            }
            // The failure's reason is the plugin's text.
            PluginError::ExecutionFailed {
                ref plugin_id,
                ref func_name,
                ref message,
                ..
            } => AppError::PluginFailed(PluginFailure::new(
                plugin_id,
                "A plugin call the request needed failed",
                &format!("{func_name}: {message}"),
            )),
            _ => AppError::Internal(err.to_string()),
        }
    }
}

/// What a plugin failed ([`AppError::PluginFailed`]): `what` happened to
/// `plugin_id`, with `text` the plugin gave. Built only by
/// [`PluginFailure::new`], which keeps `text` as
/// `plugin_core::guest_log::plugin_text` makes it, so no log line or debug
/// print of the error carries more of the plugin's text than one escaped,
/// bounded line.
#[derive(Debug)]
pub struct PluginFailure {
    plugin_id: String,
    what: &'static str,
    text: String,
}

impl PluginFailure {
    pub fn new(plugin_id: &str, what: &'static str, text: &str) -> Self {
        Self {
            plugin_id: plugin_id.to_string(),
            what,
            text: plugin_core::guest_log::plugin_text(text).into_owned(),
        }
    }

    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    /// Log the failure as a host line about its plugin.
    pub fn log(&self) {
        plugin_core::guest_log::about(&self.plugin_id, self.what, &self.text);
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

impl From<broccoli_api_types::visibility::PluginOutage> for AppError {
    fn from(outage: broccoli_api_types::visibility::PluginOutage) -> Self {
        use broccoli_api_types::visibility::PluginOutage;
        match outage {
            PluginOutage::Disabled { plugin_id } => AppError::PluginDisabled(plugin_id),
            PluginOutage::NotLoaded { plugin_id } => AppError::PluginNotLoaded(plugin_id),
            PluginOutage::ServedUnready { plugin_id } => AppError::PluginServedUnready(plugin_id),
            PluginOutage::NotLoadedHere { plugin_id } => AppError::PluginNotLoadedHere(plugin_id),
            PluginOutage::Unavailable => AppError::PluginUnavailable,
        }
    }
}

impl From<AssetError> for AppError {
    fn from(err: AssetError) -> Self {
        match err {
            AssetError::NotFound => AppError::NotFound("Asset not found".into()),
            AssetError::NoWebConfig => AppError::NotFound("Plugin does not have web assets".into()),
            AssetError::PathTraversal => AppError::PermissionDenied,
            AssetError::Io(_) | AssetError::Internal(_) => AppError::Internal(err.to_string()),
        }
    }
}

/// A multipart body that could not be read: over the route's body limit (413),
/// or malformed (400).
impl From<axum::extract::multipart::MultipartError> for AppError {
    fn from(err: axum::extract::multipart::MultipartError) -> Self {
        if err.status() == StatusCode::PAYLOAD_TOO_LARGE {
            AppError::PayloadTooLarge(
                "The request body is larger than this endpoint accepts".into(),
            )
        } else {
            AppError::Validation(format!("Malformed multipart body: {err}"))
        }
    }
}

impl From<TypedMultipartError> for AppError {
    fn from(err: TypedMultipartError) -> Self {
        match err {
            TypedMultipartError::MissingField { .. }
            | TypedMultipartError::WrongFieldType { .. }
            | TypedMultipartError::DuplicateField { .. }
            | TypedMultipartError::UnknownField { .. }
            | TypedMultipartError::InvalidEnumValue { .. }
            | TypedMultipartError::NamelessField => AppError::Validation(err.to_string()),
            TypedMultipartError::FieldTooLarge { .. } => AppError::PayloadTooLarge(err.to_string()),
            TypedMultipartError::InvalidRequestBody { source } => source.into(),
            TypedMultipartError::InvalidRequest { .. } => AppError::Validation(err.to_string()),
            _ => AppError::Internal(err.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every designed state (a code marked `retryable`) is answered with
    /// `Retry-After` and is never logged as the host failing; an internal
    /// error is.
    #[tokio::test]
    async fn every_retryable_code_answers_a_designed_state_not_a_failure() {
        let answers = [
            AppError::RateLimited { retry_after: 3 },
            AppError::Overloaded { retry_after: 3 },
            AppError::SignInBusy { retry_after: 3 },
            AppError::ContestTypeUnavailable("alpha".into()),
            AppError::ContestTypeDisabled {
                contest_type: "alpha".into(),
                plugin_id: "beta".into(),
            },
            AppError::PluginUnavailable,
            AppError::PluginDisabled("beta".into()),
            AppError::PluginNotLoaded("beta".into()),
            AppError::PluginServedUnready("beta".into()),
            AppError::PluginNotLoadedHere("beta".into()),
            AppError::PluginOutdatedHere("beta".into()),
            AppError::StorageUnavailable,
            AppError::DatabaseUnavailable,
            AppError::DatabaseBusy,
            AppError::QueueUnavailable,
            AppError::LiveUpdatesOff,
        ];
        let mut answered = std::collections::BTreeSet::new();
        for answer in answers {
            let response = answer.into_response();
            assert!(response.headers().contains_key("Retry-After"));
            assert!(!is_host_failure(&response));
            let body = to_bytes(response.into_body(), 4096).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            answered.insert(body["code"].as_str().unwrap().to_string());
        }
        let retryable: std::collections::BTreeSet<String> = HostCode::ALL
            .iter()
            .filter(|code| code.is_retryable())
            .map(|code| code.as_str().to_string())
            .collect();
        assert_eq!(answered, retryable, "every retryable code is answered here");
        assert!(is_host_failure(
            &AppError::Internal("x".into()).into_response()
        ));
    }

    /// An infrastructure outage is marked for the access log's warning, and
    /// no other answer is: the mark follows the declared level of the code
    /// the body carries (`HostCode::designed_level`).
    #[tokio::test]
    async fn only_an_infrastructure_outage_is_marked_for_a_warning() {
        use broccoli_api_types::error::DesignedLevel;
        let mut marked = Vec::new();
        for answer in [
            AppError::DatabaseUnavailable,
            AppError::QueueUnavailable,
            AppError::StorageUnavailable,
            AppError::DatabaseBusy,
            AppError::PluginUnavailable,
            AppError::PluginNotLoadedHere("p".into()),
            AppError::Overloaded { retry_after: 5 },
            AppError::Internal("x".into()),
        ] {
            let response = answer.into_response();
            let mark = infrastructure_down(&response);
            let body = to_bytes(response.into_body(), 4096).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let code = HostCode::of(body["code"].as_str().unwrap());
            let expected = code.filter(|c| c.designed_level() == Some(DesignedLevel::Warn));
            assert_eq!(mark, expected, "{body}");
            marked.extend(mark);
        }
        assert_eq!(
            marked,
            [
                HostCode::DatabaseUnavailable,
                HostCode::QueueUnavailable,
                HostCode::StorageUnavailable
            ]
        );
    }

    /// A plugin's failure is a 500 the host does not log as its own: the
    /// plugin's line about it is the only one, under the plugin's budget.
    #[test]
    fn a_server_error_a_plugin_caused_is_not_logged_as_the_hosts() {
        let plugin = AppError::PluginFailed(PluginFailure::new("p", "A route failed", "boom"))
            .into_response();
        assert_eq!(plugin.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!is_host_failure(&plugin));
        let host = AppError::Internal("x".into()).into_response();
        assert!(is_host_failure(&host));
        assert!(!is_host_failure(
            &AppError::NotFound("x".into()).into_response()
        ));
    }
    use axum::body::to_bytes;

    #[tokio::test]
    async fn storage_that_does_not_answer_is_a_retryable_503() {
        let err = AppError::from(StorageError::Unavailable("refused".into()));
        let response = err.into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response.headers()["Retry-After"],
            STORAGE_RETRY_AFTER_SECS.to_string()
        );
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["code"], "STORAGE_UNAVAILABLE");
    }

    /// A saturated pool and a lost database are both retryable, and say
    /// which they are: a busy server is not a down one.
    #[tokio::test]
    async fn a_busy_database_and_a_lost_one_answer_apart() {
        for (err, code, retry_after) in [
            (
                common::db::pool_busy(),
                "DATABASE_BUSY",
                DATABASE_BUSY_RETRY_AFTER_SECS,
            ),
            (
                DbErr::ConnectionAcquire(sea_orm::ConnAcquireErr::Timeout),
                "DATABASE_UNAVAILABLE",
                DATABASE_RETRY_AFTER_SECS,
            ),
        ] {
            let response = AppError::from(err).into_response();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(response.headers()["Retry-After"], retry_after.to_string());
            let body: serde_json::Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap())
                    .unwrap();
            assert_eq!(body["code"], code);
        }
    }

    #[tokio::test]
    async fn a_queue_that_does_not_answer_is_a_retryable_503() {
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        let response = AppError::from(redis::RedisError::from(refused)).into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response.headers()["Retry-After"],
            QUEUE_RETRY_AFTER_SECS.to_string()
        );
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["code"], "QUEUE_UNAVAILABLE");

        let reply = redis::RedisError::from((redis::ErrorKind::UnexpectedReturnType, "WRONGTYPE"));
        assert!(matches!(AppError::from(reply), AppError::Internal(_)));
    }

    /// Durable-queue backpressure must surface as
    /// `503 Service Unavailable` with code `QUEUE_OVERLOADED` and the
    /// `Retry-After` header populated from the variant payload. Re-tagging
    /// the variant or dropping the header branch fails here.
    /// The idempotency replay refusals are API contracts the web client
    /// branches on; each has its own code (all 409).
    #[tokio::test]
    async fn idempotency_replay_refusals_have_distinct_codes() {
        for (err, code) in [
            (
                AppError::IdempotencyKeyInProgress,
                "IDEMPOTENCY_KEY_IN_PROGRESS",
            ),
            (
                AppError::IdempotencyResponseTooLarge,
                "IDEMPOTENCY_RESPONSE_TOO_LARGE",
            ),
            (
                AppError::IdempotencyResponseNotStored,
                "IDEMPOTENCY_RESPONSE_NOT_STORED",
            ),
            (
                AppError::IdempotencyOutcomeUnknown,
                "IDEMPOTENCY_OUTCOME_UNKNOWN",
            ),
        ] {
            let response = err.into_response();
            assert_eq!(response.status(), StatusCode::CONFLICT);
            let body = to_bytes(response.into_body(), 4096).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["code"], code);
        }
    }

    #[tokio::test]
    async fn overloaded_maps_to_503_with_retry_after() {
        let err = AppError::Overloaded { retry_after: 7 };
        let response = err.into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response
                .headers()
                .get("Retry-After")
                .expect("Retry-After header"),
            "7"
        );

        let body_bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let body: serde_json::Value = serde_json::from_slice(&body_bytes).expect("json");
        assert_eq!(body["code"], "QUEUE_OVERLOADED");
    }

    #[tokio::test]
    async fn a_plugin_that_cannot_answer_now_is_a_503_with_retry_after() {
        for err in [
            PluginError::Unavailable {
                plugin_id: "p".into(),
                func_name: "f".into(),
            },
            PluginError::ShuttingDown,
            PluginError::InstanceBuild {
                plugin_id: "p".into(),
                message: "out of memory".into(),
            },
        ] {
            let response = AppError::from(err).into_response();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(
                response.headers().get("Retry-After").unwrap(),
                &PLUGIN_RETRY_AFTER_SECS.to_string()
            );
            let body = to_bytes(response.into_body(), 4096).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["code"], "PLUGIN_UNAVAILABLE");
        }
    }

    /// A plugin call failed by its database's outage names the database: a
    /// 503 DATABASE_UNAVAILABLE with the database's Retry-After, not the
    /// plugin's "busy".
    #[tokio::test]
    async fn a_plugin_call_failed_by_a_database_outage_is_the_databases_503() {
        let response = AppError::from(PluginError::DatabaseUnavailable {
            plugin_id: "p".into(),
            func_name: "f".into(),
        })
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response.headers().get("Retry-After").unwrap(),
            &DATABASE_RETRY_AFTER_SECS.to_string()
        );
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["code"], "DATABASE_UNAVAILABLE");
    }

    /// A plugin call failed by its database's saturated pool names the
    /// database as busy: a 503 DATABASE_BUSY with the busy Retry-After.
    /// A server behind the fleet's published plugin version refuses that
    /// plugin's config writes as a retryable 503 that names the plugin.
    #[tokio::test]
    async fn a_write_on_a_server_behind_the_published_version_is_a_503_to_retry() {
        let response = AppError::PluginOutdatedHere("epsilon".into()).into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response.headers().get("Retry-After").unwrap(),
            &OUTDATED_RETRY_AFTER_SECS.to_string()
        );
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["code"], "PLUGIN_OUTDATED_HERE");
        assert_eq!(body["details"]["plugin_id"], "epsilon", "{body}");
    }

    #[tokio::test]
    async fn a_plugin_call_failed_by_a_busy_database_is_the_databases_busy_503() {
        let response = AppError::from(PluginError::DatabaseBusy {
            plugin_id: "p".into(),
            func_name: "f".into(),
        })
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response.headers().get("Retry-After").unwrap(),
            &DATABASE_BUSY_RETRY_AFTER_SECS.to_string()
        );
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["code"], "DATABASE_BUSY");
    }

    /// Every answer about one plugin (a code marked `names_plugin`) names
    /// it in `details.plugin_id`, which a client turns into the plugin's
    /// name in the user's language.
    #[tokio::test]
    async fn every_answer_about_a_plugin_names_it_in_its_details() {
        let answers = [
            AppError::PluginExists("beta".into()),
            AppError::LanguagePackTaken {
                locale: "en".into(),
                plugin_id: "beta".into(),
            },
            AppError::ContestTypeDisabled {
                contest_type: "alpha".into(),
                plugin_id: "beta".into(),
            },
            AppError::PluginDisabled("beta".into()),
            AppError::PluginNotLoaded("beta".into()),
            AppError::PluginServedUnready("beta".into()),
            AppError::PluginNotLoadedHere("beta".into()),
            AppError::PluginOutdatedHere("beta".into()),
        ];
        let mut answered = std::collections::BTreeSet::new();
        for answer in answers {
            let body = to_bytes(answer.into_response().into_body(), 4096)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["details"]["plugin_id"], "beta", "{body}");
            answered.insert(body["code"].as_str().unwrap().to_string());
        }
        let naming: std::collections::BTreeSet<String> = HostCode::ALL
            .iter()
            .filter(|code| code.names_plugin())
            .map(|code| code.as_str().to_string())
            .collect();
        assert_eq!(
            answered, naming,
            "every code about a plugin is answered here"
        );
    }

    /// A plugin another replica serves but this one lacks is answered by
    /// name, retried once the gateway has moved the browser to a replica
    /// that serves it.
    #[tokio::test]
    async fn a_plugin_missing_here_is_a_503_naming_it_retried_after_the_gateway_moves() {
        use broccoli_api_types::visibility::PluginOutage;
        let response = AppError::from(PluginOutage::NotLoadedHere {
            plugin_id: "beta".into(),
        })
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response.headers().get("Retry-After").unwrap(),
            &NOT_LOADED_HERE_RETRY_AFTER_SECS.to_string()
        );
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["code"], "PLUGIN_NOT_LOADED_HERE");
        assert_eq!(body["details"], serde_json::json!({ "plugin_id": "beta" }));
    }

    /// Every 503 is retryable and says when to ask again. A disabled plugin
    /// is one: what needs it is parked, not failed, and serves again once an
    /// administrator enables it, so the answer carries Retry-After.
    #[tokio::test]
    async fn a_disabled_plugin_is_a_503_naming_it_with_retry_after() {
        use broccoli_api_types::visibility::PluginOutage;
        let disabled = AppError::ContestTypeDisabled {
            contest_type: "alpha".into(),
            plugin_id: "beta".into(),
        }
        .into_response();
        assert_eq!(disabled.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            disabled.headers().get("Retry-After").unwrap(),
            &DISABLED_RETRY_AFTER_SECS.to_string()
        );
        let response = AppError::from(PluginOutage::Disabled {
            plugin_id: "beta".into(),
        })
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response.headers().get("Retry-After").unwrap(),
            &DISABLED_RETRY_AFTER_SECS.to_string()
        );
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["code"], "PLUGIN_DISABLED");
        assert!(
            body["message"].as_str().unwrap().contains("'beta'"),
            "{body}"
        );
        // The plugin is named in the details too, for clients that say it in
        // the user's language.
        assert_eq!(body["details"], serde_json::json!({ "plugin_id": "beta" }));
        // So is a plugin that is loaded on no server.
        let response = AppError::PluginNotLoaded("beta".into()).into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["code"], "PLUGIN_NOT_LOADED");
        assert_eq!(body["details"], serde_json::json!({ "plugin_id": "beta" }));

        let response = AppError::from(PluginOutage::Unavailable).into_response();
        assert_eq!(
            response.headers().get("Retry-After").unwrap(),
            &PLUGIN_RETRY_AFTER_SECS.to_string()
        );
    }

    /// Sanity check that 429 RateLimited and 503 Overloaded both
    /// flow Retry-After through `IntoResponse` - the implementation
    /// shares the branch, so a regression in either path would also
    /// drop the header for the other.
    #[tokio::test]
    async fn rate_limited_still_maps_to_429_with_retry_after() {
        let err = AppError::RateLimited { retry_after: 1 };
        let response = err.into_response();

        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            response
                .headers()
                .get("Retry-After")
                .expect("Retry-After header"),
            "1"
        );
    }
}

//! The error body every failed request returns.

use serde::{Deserialize, Serialize};

/// What went wrong. `code` and `details` are the contract a client reads;
/// `message` is an English diagnostic for logs and for people reading the
/// API, the same whatever `Accept-Language` says. A client shows the user its
/// own text for `code` (the web app's `apiError.<code>` keys) and, for a
/// refused config, for each `details.fields[]` entry (its `kind` and
/// parameters, or the plugin's translation `key`). A code a plugin sent (a
/// plugin route's client error, a hook's rejection) is `<plugin id>.<CODE>`,
/// translated only by `<plugin id>.apiError.<CODE>` in that plugin's pack; a
/// code without a plugin id is the server's own.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ErrorBody {
    /// Machine-readable error code. Any POST sent with an `Idempotency-Key`
    /// can also answer: 422 `IDEMPOTENCY_KEY_MISMATCH` (key reused for a
    /// different method, path, query or body); 409 `IDEMPOTENCY_KEY_IN_PROGRESS`
    /// (the original is still running); 409 `IDEMPOTENCY_RESPONSE_NOT_STORED`
    /// (the original succeeded but its response carried credentials and was not
    /// kept); 409 `IDEMPOTENCY_RESPONSE_TOO_LARGE` (the original succeeded but
    /// its response was too large to keep); 409 `IDEMPOTENCY_OUTCOME_UNKNOWN`
    /// (the original failed or was cut off after it started and may have taken
    /// effect); 413 `PAYLOAD_TOO_LARGE` (body too large for an idempotent
    /// request).
    #[schema(example = "VALIDATION_ERROR")]
    pub code: String,
    /// An English description for logs and developers; never translated.
    #[schema(example = "Title must be 1-256 characters")]
    pub message: String,
    /// What the code is about, in a shape each code documents: for example
    /// `fields` for `VALIDATION_ERROR` on a config, `issues` for
    /// `CONFIG_WOULD_BREAK`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

/// Declares [`HostCode`] from one list: each code's variant, its wire string,
/// and whether a client shows its own text for it.
/// The level the host logs a designed-state answer at
/// ([`HostCode::designed_level`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignedLevel {
    /// An outage of infrastructure every request needs: an operator should
    /// hear of it, rate-limited.
    Warn,
    /// Any other designed state, which a retrying client or a gateway asks
    /// for over and over.
    Debug,
}

macro_rules! host_codes {
    ($(
        $(#[$doc:meta])*
        $variant:ident = $code:literal $(, $flag:ident)*;
    )*) => {
        /// Every error code the host itself sends or records: an API error's
        /// `code`, and the error code of a judgement or code run that the
        /// host (not a plugin) ended. A plugin's own codes reach clients as
        /// `<plugin_id>.<CODE>` and are not here.
        ///
        /// Each code has its own text in every language pack
        /// (`apiError.<CODE>`), except a `generic` one, which a client
        /// describes by its kind and the server's detail. A code marked
        /// `names_plugin` is about one plugin: its answer names it in
        /// `details.plugin_id`, and its text says it as `{plugin}`, which a
        /// client fills with the plugin's name. A code marked `retryable` is
        /// a designed state answered with `Retry-After`, never a failure; one
        /// also marked `infrastructure` is an outage of what every request
        /// needs (the database, the queue, storage), which an operator hears
        /// of at warn ([`DesignedLevel`]).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum HostCode {
            $(
                $(#[$doc])*
                #[serde(rename = $code)]
                $variant,
            )*
        }

        impl HostCode {
            /// Every host code.
            pub const ALL: &'static [HostCode] = &[$(Self::$variant),*];

            /// The code as it is sent and stored.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)*
                }
            }

            /// Whether clients show their own text for this code rather than
            /// describing it by its kind and the server's detail.
            pub const fn has_own_text(self) -> bool {
                match self {
                    $(Self::$variant => !host_codes!(@has generic; $($flag)*),)*
                }
            }

            /// Whether an answer with this code is about one plugin, which
            /// it names in `details.plugin_id` and its text as `{plugin}`.
            pub const fn names_plugin(self) -> bool {
                match self {
                    $(Self::$variant => host_codes!(@has names_plugin; $($flag)*),)*
                }
            }

            /// Whether an answer with this code is a state the platform is
            /// designed to be in for a while (an outage, a plugin out, a
            /// queue full), answered with `Retry-After` and served again once
            /// it passes: never the host failing.
            pub const fn is_retryable(self) -> bool {
                match self {
                    $(Self::$variant => host_codes!(@has retryable; $($flag)*),)*
                }
            }

            /// Whether an answer with this code says infrastructure every
            /// request needs is down: the database, the queue or storage.
            pub const fn is_infrastructure_down(self) -> bool {
                match self {
                    $(Self::$variant => host_codes!(@has infrastructure; $($flag)*),)*
                }
            }

            /// How the host logs an answer with this code, when it is a
            /// designed state ([`Self::is_retryable`]): at warn for an
            /// infrastructure outage, at debug for every other one; `None`
            /// for any other code, which its status logs.
            pub const fn designed_level(self) -> Option<DesignedLevel> {
                if !self.is_retryable() {
                    None
                } else if self.is_infrastructure_down() {
                    Some(DesignedLevel::Warn)
                } else {
                    Some(DesignedLevel::Debug)
                }
            }

            /// The code `code` is sent as, if it is a host code.
            pub fn of(code: &str) -> Option<HostCode> {
                Self::ALL.iter().copied().find(|c| c.as_str() == code)
            }
        }
    };
    (@has $want:ident;) => { false };
    (@has generic; generic $($rest:ident)*) => { true };
    (@has names_plugin; names_plugin $($rest:ident)*) => { true };
    (@has retryable; retryable $($rest:ident)*) => { true };
    (@has infrastructure; infrastructure $($rest:ident)*) => { true };
    (@has $want:ident; $other:ident $($rest:ident)*) => {
        host_codes!(@has $want; $($rest)*)
    };
}

host_codes! {
    // API errors.
    /// A request field is invalid; the detail names it.
    ValidationError = "VALIDATION_ERROR", generic;
    ConfigNamespaceNotFound = "CONFIG_NAMESPACE_NOT_FOUND";
    ConfigWouldBreak = "CONFIG_WOULD_BREAK";
    /// A judgement to apply was judged against inputs its problem has
    /// changed since (test data, limits, checker or other files); the
    /// request may force it.
    JudgedOnOtherInputs = "JUDGED_ON_OTHER_INPUTS";
    PayloadTooLarge = "PAYLOAD_TOO_LARGE";
    TokenMissing = "TOKEN_MISSING";
    TokenInvalid = "TOKEN_INVALID";
    /// A broadcast key that is malformed, unknown or revoked: an organizer
    /// revoked it, or it was copied wrong.
    BroadcastKeyInvalid = "BROADCAST_KEY_INVALID";
    InvalidCredentials = "INVALID_CREDENTIALS";
    PermissionDenied = "PERMISSION_DENIED";
    ContestNotRegistered = "CONTEST_NOT_REGISTERED";
    /// The contest is paused: nobody submits or runs code until an
    /// organizer resumes it.
    ContestPaused = "CONTEST_PAUSED";
    /// A pause was asked for while the contest is already paused.
    ContestAlreadyPaused = "CONTEST_ALREADY_PAUSED";
    /// A resume was asked for while the contest is not paused.
    ContestNotPaused = "CONTEST_NOT_PAUSED";
    /// A pause was asked for while the contest is not running.
    ContestNotRunning = "CONTEST_NOT_RUNNING";
    /// The contest's type does not follow the contest clock (its plugin did
    /// not declare `follows_contest_clock`), so the contest cannot be paused.
    ContestClockUnsupported = "CONTEST_CLOCK_UNSUPPORTED";
    /// A contestant who starts late acted before their own start.
    ContestTimeNotStarted = "CONTEST_TIME_NOT_STARTED";
    /// A contestant read or acted in a contest before it started.
    ContestNotStarted = "CONTEST_NOT_STARTED";
    /// A contestant acted (submitted, ran code, registered) after the
    /// contest, or their own window in it, ended.
    ContestEnded = "CONTEST_ENDED";
    /// A contestant tried to leave a contest that has started: their
    /// results already count.
    ContestAlreadyStarted = "CONTEST_ALREADY_STARTED";
    /// The registration to remove is a disqualified participant's.
    ParticipantDisqualified = "PARTICIPANT_DISQUALIFIED";
    /// A start offset change for a participant who has already submitted or
    /// run code in the contest: their results already count from their start.
    StartOffsetAfterActivity = "START_OFFSET_AFTER_ACTIVITY";
    /// A change to a contestant's time once the contest has ended for
    /// everyone, or a late start that would begin at or after its end: it
    /// would reopen the contest.
    TimeAdjustmentAfterEnd = "TIME_ADJUSTMENT_AFTER_END";
    /// A contestant paused alone by an organizer acted before they resumed
    /// them.
    ParticipantPaused = "PARTICIPANT_PAUSED";
    /// A pause asked for a contestant who is already paused.
    ParticipantAlreadyPaused = "PARTICIPANT_ALREADY_PAUSED";
    /// A resume asked for a contestant who is not paused.
    ParticipantNotPaused = "PARTICIPANT_NOT_PAUSED";
    /// A pause asked for a contestant whose own time is not running (before
    /// their start or after their end).
    ParticipantNotRunning = "PARTICIPANT_NOT_RUNNING";
    /// The server running an import stopped before it finished; nothing of
    /// it was kept, so it can be started again.
    ImportInterrupted = "IMPORT_INTERRUPTED";
    NotFound = "NOT_FOUND", generic;
    /// The record exists, but the content the server keeps for it in
    /// storage (a file's bytes, a test case body) is missing there.
    ContentMissing = "CONTENT_MISSING";
    MethodNotAllowed = "METHOD_NOT_ALLOWED";
    Conflict = "CONFLICT", generic;
    RegistrationClosed = "REGISTRATION_CLOSED";
    UsernameTaken = "USERNAME_TAKEN";
    PluginExists = "PLUGIN_EXISTS", names_plugin;
    LanguagePackTaken = "LANGUAGE_PACK_TAKEN", names_plugin;
    PluginNotReady = "PLUGIN_NOT_READY";
    PluginLoadFailed = "PLUGIN_LOAD_FAILED";
    PluginUploadDisabled = "PLUGIN_UPLOAD_DISABLED";
    RateLimited = "RATE_LIMITED", retryable;
    /// A problem's stored submission format does not parse: its row is
    /// broken, and it takes no submission until an admin saves the format
    /// again.
    SubmissionFormatBroken = "SUBMISSION_FORMAT_BROKEN";
    ContestTypeLocked = "CONTEST_TYPE_LOCKED";
    /// The contest has started and has a submission, a code run or a pause,
    /// each placed on the clock its start anchors: the start is fixed.
    ContestStartLocked = "CONTEST_START_LOCKED";
    PracticeNotJudged = "PRACTICE_NOT_JUDGED";
    PluginSqlContended = "PLUGIN_SQL_CONTENDED";
    PluginSqlConnectionLost = "PLUGIN_SQL_CONNECTION_LOST";
    ContestTypeUnavailable = "CONTEST_TYPE_UNAVAILABLE", retryable;
    ContestTypeDisabled = "CONTEST_TYPE_DISABLED", names_plugin, retryable;
    QueueOverloaded = "QUEUE_OVERLOADED", retryable;
    /// The server's password checks are too far behind to check a sign-in
    /// in time: the sign-in was neither checked nor counted.
    SignInBusy = "SIGN_IN_BUSY", retryable;
    PluginUnavailable = "PLUGIN_UNAVAILABLE", retryable;
    PluginDisabled = "PLUGIN_DISABLED", names_plugin, retryable;
    StorageUnavailable = "STORAGE_UNAVAILABLE", retryable, infrastructure;
    /// The server's database cannot be reached or cannot serve connections.
    DatabaseUnavailable = "DATABASE_UNAVAILABLE", retryable, infrastructure;
    /// The server's database answers, but every connection the server keeps
    /// to it was in use: the server is busy, not down.
    DatabaseBusy = "DATABASE_BUSY", retryable;
    /// The server's message queue (Redis) cannot be reached.
    QueueUnavailable = "QUEUE_UNAVAILABLE", retryable, infrastructure;
    /// Live updates are off: a page polls, and asks for its stream again
    /// after `Retry-After`.
    LiveUpdatesOff = "LIVE_UPDATES_OFF", retryable;
    /// A plugin hook refused the request without a code of its own.
    PluginRejected = "PLUGIN_REJECTED";
    IdempotencyKeyInProgress = "IDEMPOTENCY_KEY_IN_PROGRESS";
    IdempotencyKeyMismatch = "IDEMPOTENCY_KEY_MISMATCH";
    IdempotencyResponseTooLarge = "IDEMPOTENCY_RESPONSE_TOO_LARGE";
    IdempotencyResponseNotStored = "IDEMPOTENCY_RESPONSE_NOT_STORED";
    IdempotencyOutcomeUnknown = "IDEMPOTENCY_OUTCOME_UNKNOWN";
    InternalError = "INTERNAL_ERROR";
    // Submission admission.
    /// The plugin's submission slot changed while the submission was admitted.
    SubmissionInFlight = "SUBMISSION_IN_FLIGHT";
    /// The admission state the plugin checked changed meanwhile.
    SubmissionStateChanged = "SUBMISSION_STATE_CHANGED";
    /// The submission arrived after the plugin's admission window closed.
    SubmissionTooLate = "SUBMISSION_TOO_LATE";
    // Judgement and code run errors.
    ProblemNotFound = "PROBLEM_NOT_FOUND";
    DatabaseError = "DATABASE_ERROR";
    InvalidFiles = "INVALID_FILES";
    BlobStoreError = "BLOB_STORE_ERROR";
    SerializationError = "SERIALIZATION_ERROR";
    PluginError = "PLUGIN_ERROR";
    PluginInvalidOutput = "PLUGIN_INVALID_OUTPUT";
    PluginExecutionError = "PLUGIN_EXECUTION_ERROR";
    DispatchTimeout = "DISPATCH_TIMEOUT";
    PluginSessionAborted = "PLUGIN_SESSION_ABORTED";
    PluginNoVerdict = "PLUGIN_NO_VERDICT";
    /// The queue was unreachable for one of the judgement's operations.
    QueueUnreachable = "QUEUE_UNREACHABLE";
    /// The queue lost one of the judgement's operations or its reply.
    OperationLost = "OPERATION_LOST";
    /// The worker that took an operation lacks a platform tool it needs.
    PlatformToolMissing = "PLATFORM_TOOL_MISSING";
    /// No live worker takes work.
    NoCapableWorker = "NO_CAPABLE_WORKER";
    /// An operation names a blob the store does not hold (a problem's test
    /// data or file that is gone): every attempt fails the same way, so the
    /// failure stands until an administrator restores the data.
    InputMissing = "INPUT_MISSING";
    /// A plugin the request or work needs is enabled and served by another
    /// live replica, but not loaded on this one: a request is retried once
    /// the gateway moves it to a replica that serves the plugin, and work
    /// this replica took goes back to the queue.
    PluginNotLoadedHere = "PLUGIN_NOT_LOADED_HERE", names_plugin, retryable;
    /// No enabled plugin provides a key the work needs (its contest type,
    /// problem type, checker format or language), and the replica that took
    /// it had none loaded: no replica will ever run it, so it stands.
    NoProvider = "NO_PROVIDER";
    /// A plugin the request needs is enabled and loaded on no live replica:
    /// what it provides waits for a replica to load it; retried.
    PluginNotLoaded = "PLUGIN_NOT_LOADED", names_plugin, retryable;
    /// A plugin the request needs is enabled and served only by live
    /// replicas that are not ready, so the gateway sends no browser to one:
    /// it waits for one of them to be ready; retried.
    PluginServedUnready = "PLUGIN_SERVED_UNREADY", names_plugin, retryable;
    /// This server does not run a plugin at the version the fleet published
    /// (it still runs the previous one, or files that are not the published
    /// ones), so it writes none of that plugin's configs: the schema it
    /// knows may not mark the published one's secrets. Retried once the
    /// server loads the published version.
    PluginOutdatedHere = "PLUGIN_OUTDATED_HERE", names_plugin, retryable;
    /// The problem's checker program failed.
    CheckerFailed = "CHECKER_FAILED";
    /// A program the problem supplies besides its checker (an interactor or
    /// a manager) failed: every attempt fails the same way.
    ProblemFailed = "PROBLEM_FAILED";
    /// A program the problem supplies (an interactor or a manager) failed on
    /// a code run's custom input. Nothing checks a custom input before it
    /// reaches that program, so the likely cause is an input the problem's
    /// format does not allow, not a broken problem.
    CustomInputRejected = "CUSTOM_INPUT_REJECTED";
    /// A contest-type plugin refused the submission deterministically
    /// (`OnSubmissionOutput::refused`). Terminal: never re-judged
    /// automatically.
    PluginRefused = "PLUGIN_REFUSED";
    StuckJob = "STUCK_JOB";
    DispatchRetryExhausted = "DISPATCH_RETRY_EXHAUSTED";
    // Dead letters: why a message or a stuck unit was dead-lettered.
    /// An operation task failed past its retry budget.
    MaxRetriesExceeded = "MAX_RETRIES_EXCEEDED";
    /// The queue handed a task out past its delivery limit: every worker it
    /// reached died or wedged while holding it.
    RedeliveryExhausted = "REDELIVERY_EXHAUSTED";
    /// A queued message could not be read.
    DeserializationError = "DESERIALIZATION_ERROR";
    /// A rejudge ended in a system error that stands, so it replaced nothing:
    /// the submission keeps the result it had.
    RejudgeFailed = "REJUDGE_FAILED";
}

impl HostCode {
    /// Whether an outcome with this code is about what the caller sent, not
    /// the platform or the problem, so whoever sent it is told the code: they
    /// alone can fix it.
    pub const fn is_about_the_input(self) -> bool {
        matches!(self, Self::CustomInputRejected)
    }
}

impl std::fmt::Display for HostCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

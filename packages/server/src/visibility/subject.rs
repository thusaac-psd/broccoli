/// Who is asking. Mirrors the field naming already used by
/// `broccoli_types::FilterSubmissionInput` so the wire shape stays familiar.
#[derive(Debug, Clone)]
pub struct Subject {
    pub user_id: Option<i32>,
    pub authenticated: bool,
    pub permissions: Vec<String>,
    admin_override: bool,
}

impl Subject {
    pub fn from_auth_user(auth_user: &crate::extractors::auth::AuthUser) -> Self {
        Self {
            user_id: Some(auth_user.user_id),
            authenticated: true,
            permissions: auth_user.permissions.clone(),
            admin_override: false,
        }
    }

    pub fn anonymous() -> Self {
        Self {
            user_id: None,
            authenticated: false,
            permissions: Vec::new(),
            admin_override: false,
        }
    }

    /// Skips `host_decide`/`query_plugins` entirely and resolves every
    /// `decide`/`decide_batch` call to `Allow` with zero DB queries and zero
    /// plugin calls (see `host_decide`'s `is_admin_override()` branch).
    /// Currently has NO production call sites - only the two tests that pin
    /// this short-circuit (`host_rules::admin_override_allows_everything_without_querying`,
    /// `visibility::admin_override_allows_everything_without_reaching_plugins`)
    /// construct one. Handlers that read entities outside a viewer's own
    /// reachability (e.g. `handlers/submission/rejudge.rs`) do NOT use this:
    /// a bare `Decision::Allow` can't express what they actually need (a
    /// locked row fetch, `SELECT ... FOR UPDATE`), so calling this here
    /// would be a no-op dressed up as an access check. Those call sites
    /// instead pair an ordinary `auth_user.require_permission(...)` guard
    /// with a `visibility-bypass-audited:` comment on the raw `entity::`
    /// import itself (grep that token across `handlers/`) - and still route
    /// their *response* through the kernel under the real
    /// `Subject::from_auth_user` (see `apply_filter_to_response_after_mutation`
    /// in `rejudge.rs`). Dispatcher and migration code never construct a
    /// `Subject` at all; they run outside any HTTP request/viewer context
    /// and have no kernel to bypass. Before adding a new call site, confirm
    /// a `Decision` is actually what's needed there.
    pub fn admin_override() -> Self {
        Self {
            user_id: None,
            authenticated: true,
            permissions: Vec::new(),
            admin_override: true,
        }
    }

    /// Whether visibility plugins narrow what this subject sees. Staff (see
    /// `broccoli_server_sdk::permissions::STAFF`) see contests as
    /// the host rules show them, so plugins are never consulted for them and
    /// a plugin that cannot decide takes nothing from their view. Plugin
    /// authors rely on this: a visibility query is never asked about staff.
    pub fn narrowed_by_plugins(&self) -> bool {
        !self.admin_override && !broccoli_server_sdk::permissions::is_staff(&self.permissions)
    }

    pub fn is_admin_override(&self) -> bool {
        self.admin_override
    }

    pub fn has_permission(&self, perm: &str) -> bool {
        self.permissions.iter().any(|p| p == perm)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Read,
    Submit,
    Clarify,
    Download,
}

impl Action {
    pub fn as_wire(&self) -> &'static str {
        match self {
            Action::Read => "read",
            Action::Submit => "submit",
            Action::Clarify => "clarify",
            Action::Download => "download",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Resource {
    Contest(i32),
    Problem {
        contest_id: Option<i32>,
        problem_id: i32,
    },
    Sample {
        contest_id: Option<i32>,
        problem_id: i32,
    },
    // `attachment_id` is the REAL primary key (`problem_attachment.id`),
    // not a truncated wire id - there is no lossy identity anywhere inside
    // the host. `Uuid` is `Hash + Eq`, so `Resource` (and therefore the
    // kernel's `(Action, Resource)` per-request memo key) still works
    // unchanged. See `wire_id`'s doc comment for why the wire
    // representation must stay lossless too. `contest_id` is the same
    // request scope `Problem` and `Sample` carry: an attachment is a part
    // of its problem, read through either the standalone problem route
    // (`None`) or a contest's problem route (`Some`).
    Attachment {
        contest_id: Option<i32>,
        problem_id: i32,
        attachment_id: uuid::Uuid,
    },
    Submission(i32),
    Clarification(i32),
}

impl Resource {
    /// The resource's kind.
    pub fn kind(&self) -> plugin_core::manifest::VisibilityKind {
        use plugin_core::manifest::VisibilityKind;
        match self {
            Resource::Contest(_) => VisibilityKind::Contest,
            Resource::Problem { .. } => VisibilityKind::Problem,
            Resource::Sample { .. } => VisibilityKind::Sample,
            Resource::Attachment { .. } => VisibilityKind::Attachment,
            Resource::Submission(_) => VisibilityKind::Submission,
            Resource::Clarification(_) => VisibilityKind::Clarification,
        }
    }

    /// The resource's kind as a visibility query names it.
    pub fn wire_kind(&self) -> &'static str {
        self.kind().as_str()
    }

    /// The resource's one authoritative wire identifier, always a lossless
    /// string (decimal for the i32-native kinds, hyphenated UUID for
    /// `Attachment`). Deliberately `String`, not `i32`: truncating
    /// `Attachment`'s `Uuid` into an `i32` would collide across the whole
    /// installation's attachment table at the 32-bit birthday bound. See
    /// `QueryResource::id`'s doc comment (`broccoli-types`).
    pub fn wire_id(&self) -> String {
        match self {
            Resource::Contest(id) | Resource::Submission(id) | Resource::Clarification(id) => {
                id.to_string()
            }
            Resource::Problem { problem_id, .. } | Resource::Sample { problem_id, .. } => {
                problem_id.to_string()
            }
            Resource::Attachment { attachment_id, .. } => attachment_id.to_string(),
        }
    }

    /// The parent problem for a `Problem`/`Sample`/`Attachment` resource,
    /// `None` for the three kinds that have no problem (`Contest`,
    /// `Submission`, `Clarification`). Exists so `QueryResource.problem_id`
    /// can be populated on the wire: an attachment's own `id` is its UUID,
    /// so without this a plugin judging an attachment could not tell which
    /// problem it belongs to.
    pub fn wire_problem_id(&self) -> Option<i32> {
        self.problem_scope().map(|scope| scope.problem_id)
    }

    /// Whether a plugin that cannot decide on this resource withholds part
    /// of it ([`super::Decision::Withheld`]). A contest and a clarification are
    /// host records the host decides alone, so they stay as the host rules
    /// show them; whether a problem part may be read, and a submission's
    /// outcome, are the contest plugin's to decide.
    pub fn degrades_in_outage(&self) -> bool {
        degrades_in_outage(self.kind())
    }

    /// The `(contest scope, problem)` pair of a problem part: the problem
    /// itself, its samples, or one of its attachments. `None` for the kinds
    /// that are not part of a problem. Callers that only care about "which
    /// contest and problem is this about" match on this instead of listing
    /// the three variants again.
    pub fn problem_scope(&self) -> Option<ProblemScope> {
        match self {
            Resource::Problem {
                contest_id,
                problem_id,
            }
            | Resource::Sample {
                contest_id,
                problem_id,
            }
            | Resource::Attachment {
                contest_id,
                problem_id,
                ..
            } => Some(ProblemScope {
                contest_id: *contest_id,
                problem_id: *problem_id,
            }),
            Resource::Contest(_) | Resource::Submission(_) | Resource::Clarification(_) => None,
        }
    }
}

/// A problem as reached by one request: through the standalone problem
/// routes (`contest_id: None`) or through one contest's problem routes.
/// Handlers that serve both build one of these and derive every resource
/// they ask the kernel about from it, so the problem, its samples and its
/// attachments are always judged under the same scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProblemScope {
    pub contest_id: Option<i32>,
    pub problem_id: i32,
}

impl ProblemScope {
    pub fn standalone(problem_id: i32) -> Self {
        Self {
            contest_id: None,
            problem_id,
        }
    }

    pub fn in_contest(contest_id: i32, problem_id: i32) -> Self {
        Self {
            contest_id: Some(contest_id),
            problem_id,
        }
    }

    pub fn problem(&self) -> Resource {
        Resource::Problem {
            contest_id: self.contest_id,
            problem_id: self.problem_id,
        }
    }

    pub fn attachment(&self, attachment_id: uuid::Uuid) -> Resource {
        Resource::Attachment {
            contest_id: self.contest_id,
            problem_id: self.problem_id,
            attachment_id,
        }
    }
}

/// [`Resource::degrades_in_outage`] of every resource of `kind`.
pub(crate) fn degrades_in_outage(kind: plugin_core::manifest::VisibilityKind) -> bool {
    use plugin_core::manifest::VisibilityKind;
    match kind {
        VisibilityKind::Contest | VisibilityKind::Clarification => false,
        VisibilityKind::Problem
        | VisibilityKind::Sample
        | VisibilityKind::Attachment
        | VisibilityKind::Submission => true,
    }
}

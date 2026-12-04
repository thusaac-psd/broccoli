use chrono::{DateTime, Utc};
use sea_orm::DerivePartialModel;
use serde::{Deserialize, Serialize};

use super::shared::{
    double_option, validate_bulk_ids, validate_optional_position, validate_reorder_ids,
    validate_title,
};
use crate::error::AppError;
pub use broccoli_api_types::contest::{
    AddContestProblemRequest, BulkAddParticipantsRequest, BulkAddParticipantsResponse,
    BulkParticipantAdded, BulkParticipantCreated, ContestListItem, ContestListResponse,
    ContestPauseResponse, ContestProblemResponse, ContestResponse, ContestTimeline,
    ContestUserContextResponse, ContestWindow, CreateContestRequest, CreateUserEntry,
    PauseContestRequest,
};

#[derive(Deserialize, Default, PartialEq, utoipa::ToSchema)]
pub struct UpdateContestRequest {
    #[schema(example = "Weekly Contest #42 (Extended)")]
    pub title: Option<String>,
    #[schema(example = "Updated description...")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(example = "2025-09-30T12:00:00Z")]
    pub activate_time: Option<Option<DateTime<Utc>>>,
    #[schema(example = "2025-10-01T13:00:00Z")]
    pub start_time: Option<DateTime<Utc>>,
    #[schema(example = "2025-10-01T18:00:00Z")]
    pub end_time: Option<DateTime<Utc>>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(example = "2025-10-02T12:00:00Z")]
    pub deactivate_time: Option<Option<DateTime<Utc>>>,
    #[schema(example = false)]
    pub is_public: Option<bool>,
    #[schema(example = true)]
    pub submissions_visible: Option<bool>,
    #[schema(example = true)]
    pub show_compile_output: Option<bool>,
    #[schema(example = true)]
    pub show_participants_list: Option<bool>,
    /// Omit to keep the current type. A contest type cannot be removed.
    #[schema(example = "my-contest-type")]
    pub contest_type: Option<String>,
}

#[derive(Deserialize, Default, PartialEq, utoipa::ToSchema)]
pub struct UpdateContestProblemRequest {
    #[schema(example = "B")]
    pub label: Option<String>,
    #[schema(example = 1)]
    pub position: Option<i32>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct AddParticipantRequest {
    #[schema(example = 7)]
    pub user_id: i32,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ReorderContestProblemsRequest {
    #[schema(example = json!([3, 1, 2]))]
    pub problem_ids: Vec<i32>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ContestListQuery {
    #[param(example = 1)]
    pub page: Option<u64>,
    #[param(example = 20)]
    pub per_page: Option<u64>,
    #[param(example = "weekly")]
    pub search: Option<String>,
    #[param(example = "start_time")]
    pub sort_by: Option<String>,
    #[param(example = "asc")]
    pub sort_order: Option<String>,
    /// Only contests in this phase now: `unactivated`, `upcoming`,
    /// `running`, `ended` or `deactivated`.
    #[param(example = "running")]
    pub phase: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ContestParticipantResponse {
    #[schema(example = 1)]
    pub contest_id: i32,
    #[schema(example = 7)]
    pub user_id: i32,
    #[schema(example = "alice_wonder")]
    pub username: String,
    pub display_name: String,
    pub is_deleted: bool,
    #[schema(example = "2025-09-30T12:00:00Z")]
    pub registered_at: DateTime<Utc>,
    /// How late this contestant starts, in seconds. Only organizers
    /// (`contest:manage`) read it.
    #[schema(example = 0)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_offset_seconds: Option<i32>,
    /// The room the contestant sits in. Shown only to contest managers.
    #[schema(example = "Hall B")]
    pub room: Option<String>,
    /// The contestant's seat. Shown only to contest managers.
    #[schema(example = "B12")]
    pub seat: Option<String>,
}

/// A page of a contest's participants, for organizers.
#[derive(Serialize, utoipa::ToSchema)]
pub struct ContestRosterResponse {
    pub data: Vec<ContestParticipantResponse>,
    pub pagination: broccoli_api_types::shared::Pagination,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ContestRosterQuery {
    #[param(example = 1)]
    pub page: Option<u64>,
    #[param(example = 20)]
    pub per_page: Option<u64>,
    /// Matches the username, the display name, the room or the seat.
    #[param(example = "alice")]
    pub search: Option<String>,
    /// `registered_at` (the default), `username` or `start_offset_seconds`.
    #[param(example = "registered_at")]
    pub sort_by: Option<String>,
    #[param(example = "asc")]
    pub sort_order: Option<String>,
}

/// The largest start offset a contestant may have: a day.
pub const MAX_START_OFFSET_SECONDS: i32 = 86_400;

#[derive(Deserialize, utoipa::ToSchema)]
pub struct SetStartOffsetRequest {
    /// How late the contestant starts, in seconds, from 0 to 86400. They get
    /// the contest's full length from their own start.
    #[schema(example = 900)]
    pub start_offset_seconds: i32,
}

/// The longest room or seat name a participant may be given.
pub const SEAT_FIELD_MAX_CHARS: usize = 64;

/// The most participants one seat plan names: a whole roster.
pub const SEAT_PLAN_MAX: usize = BULK_ENROLL_USERNAMES_MAX;

/// Where one contestant sits. A blank field clears it.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct SetParticipantSeatRequest {
    #[schema(example = "Hall B")]
    pub room: Option<String>,
    #[schema(example = "B12")]
    pub seat: Option<String>,
}

/// One row of a seat plan: an enrolled contestant, by username, and where
/// they sit. A blank field clears it.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct SeatAssignment {
    #[schema(example = "team042")]
    pub username: String,
    #[schema(example = "Hall B")]
    pub room: Option<String>,
    #[schema(example = "B12")]
    pub seat: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct AssignSeatsRequest {
    pub seats: Vec<SeatAssignment>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct AssignSeatsResponse {
    /// How many enrolled contestants the plan seated.
    #[schema(example = 118)]
    pub updated: usize,
    /// Usernames the plan names that are not enrolled in the contest, in
    /// request order.
    #[schema(example = json!(["team999"]))]
    pub not_enrolled: Vec<String>,
}

/// A room or seat as stored: trimmed, and `None` when blank.
pub fn normalize_seat_field(value: Option<&str>, field: &str) -> Result<Option<String>, AppError> {
    let Some(trimmed) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    if trimmed.chars().count() > SEAT_FIELD_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "'{field}' must be at most {SEAT_FIELD_MAX_CHARS} characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::Validation(format!(
            "'{field}' must not contain control characters"
        )));
    }
    Ok(Some(trimmed.to_string()))
}

/// One seat plan row as stored: the username trimmed, room and seat
/// normalized by [`normalize_seat_field`].
pub struct SeatRow {
    pub username: String,
    pub room: Option<String>,
    pub seat: Option<String>,
}

/// A seat plan's rows, normalized, each username once.
pub fn validate_assign_seats(req: &AssignSeatsRequest) -> Result<Vec<SeatRow>, AppError> {
    if req.seats.is_empty() {
        return Err(AppError::Validation("'seats' must not be empty".into()));
    }
    if req.seats.len() > SEAT_PLAN_MAX {
        return Err(AppError::Validation(format!(
            "At most {SEAT_PLAN_MAX} seats per request"
        )));
    }
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::with_capacity(req.seats.len());
    for entry in &req.seats {
        let key = crate::entity::user::username_key(&entry.username);
        if key.is_empty() {
            return Err(AppError::Validation("Username must not be empty".into()));
        }
        if !seen.insert(key) {
            return Err(AppError::Validation(format!(
                "Duplicate username: '{}'",
                entry.username.trim()
            )));
        }
        rows.push(SeatRow {
            username: entry.username.trim().to_string(),
            room: normalize_seat_field(entry.room.as_deref(), "room")?,
            seat: normalize_seat_field(entry.seat.as_deref(), "seat")?,
        });
    }
    Ok(rows)
}

/// The `contest` columns a [`ContestListItem`] carries. `DerivePartialModel`
/// derives the selected columns from these fields (via `into_partial_model`),
/// so a field can never silently read as `None` because someone forgot to add
/// its column to a hand-written `select_only()` list, and the conversion below
/// names every field, so the projection cannot fall behind the response type.
#[derive(DerivePartialModel)]
#[sea_orm(entity = "crate::entity::contest::Entity")]
pub struct ContestListRow {
    pub id: i32,
    pub title: String,
    pub activate_time: Option<DateTime<Utc>>,
    pub start_time: DateTime<Utc>,
    pub end_time: DateTime<Utc>,
    pub deactivate_time: Option<DateTime<Utc>>,
    pub is_public: bool,
    pub submissions_visible: bool,
    pub show_compile_output: bool,
    pub show_participants_list: bool,
    pub contest_type: Option<String>,
    pub pauses: broccoli_server_sdk::types::ContestPauses,
    pub max_start_offset_seconds: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ContestListRow {
    /// The contest's phase at `now`.
    pub fn phase(&self, now: DateTime<Utc>) -> crate::utils::contest::ContestPhase {
        crate::utils::contest::phase_at(
            self.activate_time,
            self.start_time,
            self.end_time,
            self.deactivate_time,
            &self.pauses,
            self.max_start_offset_seconds,
            now,
        )
    }

    /// The list item, with the contest's phase at `now`, what keeps its type
    /// from being served (`crate::plugin_lifecycle::contest_type_outage`) and,
    /// when the viewer is a participant who starts `start_offset_seconds`
    /// late, their own window (the rule of [`contest_window`]).
    pub fn into_item(
        self,
        now: DateTime<Utc>,
        plugin_outage: Option<broccoli_api_types::visibility::PluginOutage>,
        start_offset_seconds: Option<i32>,
    ) -> ContestListItem {
        let phase = self.phase(now);
        let clock = crate::utils::contest::clock_of(self.start_time, self.end_time, &self.pauses);
        let timeline = timeline_of(&clock, self.max_start_offset_seconds);
        let my_window = start_offset_seconds
            .map(|offset| window_of(&clock.with_offset(i64::from(offset) * 1000)));
        let ContestListRow {
            id,
            title,
            activate_time,
            start_time,
            end_time,
            deactivate_time,
            is_public,
            submissions_visible,
            show_compile_output,
            show_participants_list,
            contest_type,
            pauses: _,
            max_start_offset_seconds: _,
            created_at,
            updated_at,
        } = self;
        ContestListItem {
            id,
            title,
            activate_time,
            start_time,
            end_time,
            deactivate_time,
            is_public,
            submissions_visible,
            show_compile_output,
            show_participants_list,
            contest_type,
            created_at,
            updated_at,
            phase,
            timeline,
            my_window,
            plugin_outage,
        }
    }
}

/// The contest's response, with its phase now, what keeps its type from
/// being served (`crate::plugin_lifecycle::contest_type_outage`) and, while it
/// is paused, the reason its organizers gave.
pub async fn contest_response(
    state: &crate::state::AppState,
    m: crate::entity::contest::Model,
) -> Result<ContestResponse, AppError> {
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

    use crate::entity::contest_pause;

    let now = state.clock.now();
    let phase = crate::utils::contest::contest_phase(&m, now);
    let timeline = contest_timeline(&m);
    // Read only while the contest is paused, so an unpaused contest's read
    // costs no extra query.
    let pause_reason = match timeline.paused_since {
        Some(_) => contest_pause::Entity::find()
            .select_only()
            .column(contest_pause::Column::Reason)
            .filter(contest_pause::Column::ContestId.eq(m.id))
            .filter(contest_pause::Column::EndedAt.is_null())
            .into_tuple::<String>()
            .one(&state.db)
            .await?
            .map(|reason| reason.trim().to_owned())
            .filter(|reason| !reason.is_empty()),
        None => None,
    };
    let plugin_outage = match &m.contest_type {
        Some(contest_type) => {
            crate::plugin_lifecycle::contest_type_outage(state, contest_type).await
        }
        None => None,
    };
    Ok(ContestResponse {
        id: m.id,
        title: m.title,
        description: m.description,
        activate_time: m.activate_time,
        start_time: m.start_time,
        end_time: m.end_time,
        deactivate_time: m.deactivate_time,
        is_public: m.is_public,
        submissions_visible: m.submissions_visible,
        show_compile_output: m.show_compile_output,
        show_participants_list: m.show_participants_list,
        contest_type: m.contest_type,
        created_at: m.created_at,
        updated_at: m.updated_at,
        phase,
        timeline,
        pause_reason,
        plugin_outage,
    })
}

/// The contest's [`ContestTimeline`]: its end moved by every finished pause,
/// and the pause going on, if any.
pub fn contest_timeline(m: &crate::entity::contest::Model) -> ContestTimeline {
    timeline_of(&crate::utils::contest::clock(m), m.max_start_offset_seconds)
}

/// The [`ContestTimeline`] of a contest on `clock` whose latest contestant
/// starts `max_start_offset_seconds` late: the one rule the contest and the
/// contest list both answer with.
fn timeline_of(
    clock: &broccoli_server_sdk::types::ContestClock,
    max_start_offset_seconds: i32,
) -> ContestTimeline {
    let paused_since = clock.open_pause().map(|p| p.started_ms);
    let ends_at = ends_at_ms(clock);
    let latest_ms = i64::from(max_start_offset_seconds) * 1000;
    ContestTimeline {
        ends_at: from_ms(ends_at),
        paused_since: paused_since.map(from_ms),
        closes_at: from_ms(ends_at + latest_ms),
    }
}

/// The window of a contestant in `m` who starts `start_offset_seconds` late
/// (`crate::utils::contest::participant_window` is its rule).
pub fn contest_window(
    m: &crate::entity::contest::Model,
    start_offset_seconds: i32,
) -> ContestWindow {
    window_of(&crate::utils::contest::participant_clock(
        m,
        start_offset_seconds,
    ))
}

/// The window `clock` gives its contestant: from its start until its end
/// moved by the finished pauses.
fn window_of(clock: &broccoli_server_sdk::types::ContestClock) -> ContestWindow {
    ContestWindow {
        starts_at: from_ms(clock.start_ms),
        ends_at: from_ms(ends_at_ms(clock)),
    }
}

/// When `clock` ends unless it is paused again: its end moved by the
/// finished pauses alone, since as of the open pause's start that one adds
/// nothing yet.
fn ends_at_ms(clock: &broccoli_server_sdk::types::ContestClock) -> i64 {
    let paused_since = clock.open_pause().map(|p| p.started_ms);
    clock.end_ms + clock.paused_total_ms(paused_since.unwrap_or(i64::MIN))
}

fn from_ms(ms: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or_default()
}

pub fn validate_contest_timeline(
    activate_time: Option<DateTime<Utc>>,
    start_time: DateTime<Utc>,
    end_time: DateTime<Utc>,
    deactivate_time: Option<DateTime<Utc>>,
) -> Result<(), AppError> {
    if let Some(activate) = activate_time
        && activate > start_time
    {
        return Err(AppError::Validation(
            "activate_time must be before or equal to start_time".into(),
        ));
    }
    if end_time <= start_time {
        return Err(AppError::Validation(
            "end_time must be after start_time".into(),
        ));
    }
    if let Some(deactivate) = deactivate_time
        && deactivate < end_time
    {
        return Err(AppError::Validation(
            "deactivate_time must be after or equal to end_time".into(),
        ));
    }
    Ok(())
}

pub fn validate_create_contest(req: &CreateContestRequest) -> Result<(), AppError> {
    validate_title(&req.title)?;
    if req.description.trim().is_empty() || req.description.len() > 1_000_000 {
        return Err(AppError::Validation(
            "Description must be non-empty and at most 1MB".into(),
        ));
    }
    validate_contest_timeline(
        req.activate_time.unwrap_or(None),
        req.start_time,
        req.end_time,
        req.deactivate_time.unwrap_or(None),
    )?;
    Ok(())
}

pub fn validate_update_contest(req: &UpdateContestRequest) -> Result<(), AppError> {
    if let Some(ref title) = req.title {
        validate_title(title)?;
    }
    if let Some(ref description) = req.description
        && (description.trim().is_empty() || description.len() > 1_000_000)
    {
        return Err(AppError::Validation(
            "Description must be non-empty and at most 1MB".into(),
        ));
    }
    Ok(())
}

pub fn validate_add_contest_problem(req: &AddContestProblemRequest) -> Result<(), AppError> {
    let label = req.label.trim();
    if label.is_empty() || label.chars().count() > 10 {
        return Err(AppError::Validation("Label must be 1-10 characters".into()));
    }
    validate_optional_position(req.position)
}

pub fn validate_reorder_contest_problems(
    req: &ReorderContestProblemsRequest,
) -> Result<(), AppError> {
    validate_reorder_ids(&req.problem_ids, "problem_id")
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct BulkDeleteContestProblemsRequest {
    #[schema(example = json!([5, 7, 9]))]
    pub problem_ids: Vec<i32>,
}

/// The problems to add to a contest, in the order to add them.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct BulkAddContestProblemsRequest {
    #[schema(example = json!([5, 7, 9]))]
    pub problem_ids: Vec<i32>,
}

/// The contests a bulk action acts on.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct BulkContestsRequest {
    #[schema(example = json!([3, 4]))]
    pub contest_ids: Vec<i32>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BulkDeleteContestProblemsResponse {
    #[schema(example = 3)]
    pub removed: usize,
}

pub fn validate_bulk_delete_contest_problems(
    req: &BulkDeleteContestProblemsRequest,
) -> Result<(), AppError> {
    validate_bulk_ids(&req.problem_ids, "problem_ids", 1000)
}

impl From<crate::entity::user::Model> for BulkParticipantAdded {
    fn from(user: crate::entity::user::Model) -> Self {
        Self {
            user_id: user.id,
            username: user.username,
            display_name: user.display_name,
        }
    }
}

/// The most existing users one bulk enrolment names: a whole contest's
/// roster, enrolled in one statement. Creating users costs a password hash
/// each, so `create_users` keeps the user import's smaller limit.
pub const BULK_ENROLL_USERNAMES_MAX: usize = 10_000;

pub fn validate_bulk_add_participants(req: &BulkAddParticipantsRequest) -> Result<(), AppError> {
    if req.usernames.is_empty() && req.create_users.is_empty() {
        return Err(AppError::Validation(
            "At least one of 'usernames' or 'create_users' must be provided".into(),
        ));
    }

    if req.usernames.len() > BULK_ENROLL_USERNAMES_MAX {
        return Err(AppError::Validation(format!(
            "At most {BULK_ENROLL_USERNAMES_MAX} usernames per request"
        )));
    }
    if req.create_users.len() > super::user::BULK_CREATE_USERS_MAX {
        return Err(AppError::Validation(format!(
            "At most {} create_users per request",
            super::user::BULK_CREATE_USERS_MAX
        )));
    }

    let mut seen = std::collections::HashSet::new();
    for name in &req.usernames {
        let trimmed = crate::entity::user::username_key(name);
        if trimmed.is_empty() {
            return Err(AppError::Validation("Username must not be empty".into()));
        }
        if !seen.insert(trimmed.clone()) {
            return Err(AppError::Validation(format!(
                "Duplicate username: '{}'",
                name.trim()
            )));
        }
    }
    for entry in &req.create_users {
        let trimmed = crate::entity::user::username_key(&entry.username);
        if trimmed.is_empty() {
            return Err(AppError::Validation("Username must not be empty".into()));
        }
        if !seen.insert(trimmed) {
            return Err(AppError::Validation(format!(
                "Duplicate username: '{}'",
                entry.username.trim()
            )));
        }
        super::user::validate_account_credentials(&entry.username, entry.password.as_deref())?;
    }

    Ok(())
}

pub fn validate_update_contest_problem(req: &UpdateContestProblemRequest) -> Result<(), AppError> {
    if let Some(ref label) = req.label {
        let label = label.trim();
        if label.is_empty() || label.chars().count() > 10 {
            return Err(AppError::Validation("Label must be 1-10 characters".into()));
        }
    }
    validate_optional_position(req.position)
}

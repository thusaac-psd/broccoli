use chrono::{DateTime, Utc};
use sea_orm::DerivePartialModel;
use serde::{Deserialize, Serialize};

use super::shared::{
    double_option, validate_bulk_ids, validate_optional_position, validate_reorder_ids,
    validate_title,
};
use crate::error::AppError;
pub use broccoli_api_types::contest::{
    AddContestProblemRequest, AssignSeatsRequest, AssignSeatsResponse, BulkAddParticipantsRequest,
    BulkAddParticipantsResponse, BulkParticipantAdded, BulkParticipantCreated, ContestListItem,
    ContestListResponse, ContestPauseResponse, ContestProblemResponse, ContestResponse,
    ContestTimeline, ContestUserContextResponse, ContestWindow, CopyContestRequest,
    CopyContestResponse, CreateContestRequest, CreateUserEntry, PauseContestRequest,
    SeatAssignment,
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
    /// See `ContestResponse::public_results`.
    #[schema(example = false)]
    pub public_results: Option<bool>,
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
    /// Also label the problems `A`, `B`, ... in the new order, in place of
    /// the labels they have.
    #[serde(default)]
    pub relabel: bool,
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
    /// Only contests of this registered type.
    #[param(example = "my-contest-type")]
    pub contest_type: Option<String>,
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
    /// This contestant's own time. Only organizers (`contest:manage`) read
    /// it, on the roster.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<ParticipantTimeSummary>,
    /// The room the contestant sits in. Shown only to contest managers.
    #[schema(example = "Hall B")]
    pub room: Option<String>,
    /// The contestant's seat. Shown only to contest managers.
    #[schema(example = "B12")]
    pub seat: Option<String>,
    /// The hostname of the machine the contestant uses. Shown only to
    /// contest managers.
    #[schema(example = "lab-b-12")]
    pub machine: Option<String>,
    /// The people this account stands for, a team's members, in roster
    /// order. Shown only to contest managers here; a contest's type may name
    /// them on its board.
    #[schema(example = json!(["Alice Wang", "Bob Li"]))]
    pub members: Vec<String>,
    /// The school or organisation the team comes from. Shown only to
    /// contest managers here; a contest's type may name it on its board.
    #[schema(example = "Tsinghua University")]
    pub organization: Option<String>,
    /// The team's name where its full one does not fit. Shown only to
    /// contest managers here; a contest's type may use it on its board.
    #[schema(example = "THU-1")]
    pub short_name: Option<String>,
    /// How to say the team's name, for whoever announces it. Shown only to
    /// contest managers.
    #[schema(example = "ching-hwa one")]
    pub pronunciation: Option<String>,
    /// The content hash of the team's school logo; `getTeamImage` serves
    /// it. Shown only to contest managers here; a contest's type may show
    /// it on its board.
    pub logo_hash: Option<String>,
    /// The content hash of the team's photo; `getTeamImage` serves it.
    /// Shown only to contest managers here; a contest's type may show it on
    /// its board.
    pub photo_hash: Option<String>,
    /// Set while organizers have the contestant disqualified. Shown only to
    /// contest managers here; a contest's type marks them on its board.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disqualification: Option<ParticipantDisqualification>,
}

/// A page of a contest's participants, for organizers.
#[derive(Serialize, utoipa::ToSchema)]
pub struct ContestRosterResponse {
    pub data: Vec<ContestParticipantResponse>,
    pub pagination: broccoli_api_types::shared::Pagination,
}

/// Where every participant of a contest sits, for the seat plan's preview
/// and the printed seat chart: counts per room, seats or machines two
/// participants share, and every participant in walking order.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ContestSeatingResponse {
    /// Participants in the contest.
    #[schema(example = 120)]
    pub total: usize,
    /// Participants with a seat.
    #[schema(example = 117)]
    pub seated: usize,
    /// Each room as stored, in natural order (`Hall 2` before `Hall 10`),
    /// participants with no room last as `room: null`.
    pub rooms: Vec<SeatingRoom>,
    /// Seats two or more participants share: the same room and seat once
    /// trimmed and case-folded.
    pub conflicts: Vec<SeatConflict>,
    /// Machines two or more participants share, case-folded.
    pub machine_conflicts: Vec<MachineConflict>,
    /// Every participant, by room then seat in natural order (`A2` before
    /// `A10`), those with no seat after the seated ones of their room.
    pub seats: Vec<SeatingEntry>,
}

/// One room of a contest's seating.
#[derive(Debug, Serialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct SeatingRoom {
    /// The room as stored; `null` for participants with no room.
    #[schema(example = "Hall A")]
    pub room: Option<String>,
    /// Participants in the room.
    #[schema(example = 60)]
    pub teams: usize,
    /// Those of them with a seat.
    #[schema(example = 58)]
    pub seated: usize,
}

/// A seat two or more participants are given.
#[derive(Debug, Serialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct SeatConflict {
    /// The room as the first of them has it stored.
    #[schema(example = "Hall A")]
    pub room: Option<String>,
    /// The seat as the first of them has it stored.
    #[schema(example = "A12")]
    pub seat: String,
    /// Who shares it, by username, in walking order.
    #[schema(example = json!(["team003", "team041"]))]
    pub usernames: Vec<String>,
}

/// A machine two or more participants are given.
#[derive(Debug, Serialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct MachineConflict {
    /// The machine as the first of them has it stored.
    #[schema(example = "lab-a-01")]
    pub machine: String,
    #[schema(example = json!(["team003", "team041"]))]
    pub usernames: Vec<String>,
}

/// One participant of a contest's seating.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct SeatingEntry {
    #[schema(example = 7)]
    pub user_id: i32,
    #[schema(example = "team007")]
    pub username: String,
    pub display_name: String,
    #[schema(example = "THU-1")]
    pub short_name: Option<String>,
    #[schema(example = "Tsinghua University")]
    pub organization: Option<String>,
    #[schema(example = json!(["Alice Wang", "Bob Li"]))]
    pub members: Vec<String>,
    #[schema(example = "Hall A")]
    pub room: Option<String>,
    #[schema(example = "A7")]
    pub seat: Option<String>,
    #[schema(example = "lab-a-07")]
    pub machine: Option<String>,
}

/// The order staff walk a venue in, over `(room, seat, username)`: rooms,
/// then the seats of a room, then usernames, each in natural order (`A2`
/// before `A10`, `Hall 2` before `Hall 10`) and case apart, as a person reads
/// a label (`a2` beside `A2`). Those with no room come after every room, and
/// those with no seat after their room's seats.
pub fn walking_order(
    a: (Option<&str>, Option<&str>, &str),
    b: (Option<&str>, Option<&str>, &str),
) -> std::cmp::Ordering {
    use crate::utils::text::natural_cmp;
    use std::cmp::Ordering;

    fn last_none(a: Option<&str>, b: Option<&str>) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) => {
                natural_cmp(&a.to_lowercase(), &b.to_lowercase()).then_with(|| natural_cmp(a, b))
            }
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
    last_none(a.0, b.0)
        .then_with(|| last_none(a.1, b.1))
        .then_with(|| natural_cmp(a.2, b.2))
}

/// The key every spelling of one room or seat label shares, so `A1`, `A01`,
/// `A-1` and full-width `Ａ１` are one desk: NFKC and lower case; white space
/// and `- _ . /` dropped, except that a run of them between two digits stays
/// as one `-` (`1-11` and `11-1` are two desks); and no leading zeros in a run
/// of digits.
///
/// The browser reads a seat plan by the same rule before it is imported:
/// `deskKey` in `packages/web/src/features/admin/seat-plan.ts` is its copy,
/// pinned by `two_spellings_of_one_desk_share_a_key` and the web test
/// `two spellings of one desk share a key`.
pub fn desk_key(label: &str) -> String {
    use unicode_normalization::UnicodeNormalization;

    let folded = label.nfkc().collect::<String>().to_lowercase();
    let mut key = String::with_capacity(folded.len());
    let mut rest = folded.as_str();
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_digit() {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            // Two runs of digits meet only across separators.
            if key.ends_with(|c: char| c.is_ascii_digit()) {
                key.push('-');
            }
            let number = rest[..end].trim_start_matches('0');
            key.push_str(if number.is_empty() { "0" } else { number });
            rest = &rest[end..];
        } else {
            if !c.is_whitespace() && !matches!(c, '-' | '_' | '.' | '/') {
                key.push(c);
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    key
}

/// The seating of a contest whose participants are `entries`, in any order.
pub fn seating_of(mut entries: Vec<SeatingEntry>) -> ContestSeatingResponse {
    use std::collections::HashMap;

    entries.sort_by(|a, b| {
        walking_order(
            (a.room.as_deref(), a.seat.as_deref(), &a.username),
            (b.room.as_deref(), b.seat.as_deref(), &b.username),
        )
        .then_with(|| a.user_id.cmp(&b.user_id))
    });

    let mut rooms: Vec<SeatingRoom> = Vec::new();
    for entry in &entries {
        match rooms.last_mut() {
            Some(last) if last.room == entry.room => {
                last.teams += 1;
                last.seated += usize::from(entry.seat.is_some());
            }
            _ => rooms.push(SeatingRoom {
                room: entry.room.clone(),
                teams: 1,
                seated: usize::from(entry.seat.is_some()),
            }),
        }
    }

    // A hostname is compared as a name, not as a desk's label: `lab-1` and
    // `lab-01` are two machines.
    let fold = |text: &str| text.trim().to_lowercase();
    let mut by_seat: HashMap<(Option<String>, String), Vec<usize>> = HashMap::new();
    let mut by_machine: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if let Some(seat) = &entry.seat {
            by_seat
                .entry((entry.room.as_deref().map(desk_key), desk_key(seat)))
                .or_default()
                .push(index);
        }
        if let Some(machine) = &entry.machine {
            by_machine.entry(fold(machine)).or_default().push(index);
        }
    }
    let mut seat_groups: Vec<Vec<usize>> = by_seat
        .into_values()
        .filter(|group| group.len() > 1)
        .collect();
    seat_groups.sort();
    let conflicts = seat_groups
        .into_iter()
        .map(|group| {
            let first = &entries[group[0]];
            SeatConflict {
                room: first.room.clone(),
                seat: first.seat.clone().unwrap_or_default(),
                usernames: group.iter().map(|&i| entries[i].username.clone()).collect(),
            }
        })
        .collect();
    let mut machine_groups: Vec<Vec<usize>> = by_machine
        .into_values()
        .filter(|group| group.len() > 1)
        .collect();
    machine_groups.sort();
    let machine_conflicts = machine_groups
        .into_iter()
        .map(|group| MachineConflict {
            machine: entries[group[0]].machine.clone().unwrap_or_default(),
            usernames: group.iter().map(|&i| entries[i].username.clone()).collect(),
        })
        .collect();

    ContestSeatingResponse {
        total: entries.len(),
        seated: entries.iter().filter(|e| e.seat.is_some()).count(),
        rooms,
        conflicts,
        machine_conflicts,
        seats: entries,
    }
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ContestRosterQuery {
    #[param(example = 1)]
    pub page: Option<u64>,
    #[param(example = 20)]
    pub per_page: Option<u64>,
    /// Matches the username, the display name, the room, the seat, the
    /// organization or a member's name.
    #[param(example = "alice")]
    pub search: Option<String>,
    /// `registered_at` (the default), `username`, `start_offset_seconds` or
    /// `extra_seconds`.
    #[param(example = "registered_at")]
    pub sort_by: Option<String>,
    #[param(example = "asc")]
    pub sort_order: Option<String>,
    /// A seat is set (`true`) or not (`false`).
    #[param(example = true)]
    pub seated: Option<bool>,
    /// Their own time differs from the contest's: extra time, a late start
    /// or a pause of theirs.
    #[param(example = true)]
    pub time_adjusted: Option<bool>,
    /// They stand disqualified.
    #[param(example = false)]
    pub disqualified: Option<bool>,
    /// The account names its team's members.
    #[param(example = true)]
    pub has_members: Option<bool>,
    /// Sits in this room, as stored; empty for those with no room.
    #[param(example = "Hall A")]
    pub room: Option<String>,
}

impl ContestRosterQuery {
    pub fn filters(&self) -> RosterFilters {
        RosterFilters {
            seated: self.seated,
            time_adjusted: self.time_adjusted,
            disqualified: self.disqualified,
            has_members: self.has_members,
            room: self.room.clone(),
        }
    }
}

/// Narrows a contest's roster, each by whether the participant has the
/// thing (`true`) or lacks it (`false`); a filter left out narrows nothing.
#[derive(Clone, Debug, Default, Deserialize, Serialize, utoipa::ToSchema)]
pub struct RosterFilters {
    /// A seat is set.
    #[schema(example = true)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seated: Option<bool>,
    /// Their own time differs from the contest's: extra time, a late start
    /// or a pause of theirs.
    #[schema(example = true)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_adjusted: Option<bool>,
    /// They stand disqualified.
    #[schema(example = false)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disqualified: Option<bool>,
    /// The account names its team's members.
    #[schema(example = true)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_members: Option<bool>,
    /// Sits in this room, as stored; empty for those with no room.
    #[schema(example = "Hall A")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
}

/// The roster search as an SQL condition over `contest_user` as
/// `participant` and `"user"` as `user`: the username, the display name, the
/// short name, the room, the seat, the machine's hostname, the organization
/// or a member's name contains the lower-cased `LIKE` pattern bound at
/// `pattern` (its wildcards escaped by `escape_like`). The roster page and a batch by search both use it, so a
/// batch reaches exactly who the page lists.
pub fn roster_search_condition(participant: &str, user: &str, pattern: &str) -> String {
    let matches: Vec<String> = [
        format!("{user}.username"),
        format!("{user}.display_name"),
        format!("{participant}.short_name"),
        format!("{participant}.room"),
        format!("{participant}.seat"),
        format!("{participant}.machine"),
        format!("{participant}.organization"),
        format!("{participant}.members::text"),
    ]
    .iter()
    .map(|text| format!("lower({text}) LIKE {pattern}"))
    .collect();
    format!("({})", matches.join(" OR "))
}

impl RosterFilters {
    /// The yes-or-no filters as SQL conditions on `contest_user` aliased
    /// `alias`, each a fixed expression; empty when none is set. The room
    /// filter is a value and comes from [`Self::room`].
    pub fn sql_conditions(&self, alias: &str) -> Vec<String> {
        let checks = [
            (
                self.seated,
                format!("COALESCE(btrim({alias}.seat), '') <> ''"),
            ),
            (
                self.time_adjusted,
                format!(
                    "({alias}.extra_seconds <> 0 OR {alias}.start_offset_seconds <> 0 \
                     OR jsonb_array_length({alias}.pauses) > 0)"
                ),
            ),
            (
                self.disqualified,
                format!("{alias}.disqualified_at IS NOT NULL"),
            ),
            (
                self.has_members,
                format!("jsonb_array_length({alias}.members) > 0"),
            ),
        ];
        checks
            .into_iter()
            .filter_map(|(want, condition)| {
                want.map(|want| {
                    if want {
                        condition
                    } else {
                        format!("NOT {condition}")
                    }
                })
            })
            .collect()
    }

    /// The room filter: `None` narrows nothing, `Some(None)` keeps those
    /// with no room, `Some(Some(room))` those in `room` exactly as stored.
    /// It is a value, so callers bind it rather than splice it into SQL.
    pub fn room(&self) -> Option<Option<String>> {
        self.room.as_ref().map(|room| {
            let room = room.trim();
            (!room.is_empty()).then(|| room.to_string())
        })
    }
}

/// One contestant's own time on top of the contest's clock
/// (`broccoli_types::ParticipantTime`), with the window it gives them.
#[derive(Serialize, utoipa::ToSchema)]
pub struct ParticipantTimeSummary {
    /// How late they start, in seconds: their whole window and every
    /// contest time of theirs move with it.
    #[schema(example = 0)]
    pub start_offset_seconds: i32,
    /// Extra time at the end, in seconds.
    #[schema(example = 300)]
    pub extra_seconds: i32,
    /// How long they have stood paused alone, in seconds, finished pauses
    /// only.
    #[schema(example = 0)]
    pub paused_seconds: i64,
    /// Their own window: from their start until their end, moved by the
    /// finished pauses (the contest's and their own); `paused_since` is set
    /// while they are paused alone.
    pub window: ContestWindow,
}

/// The largest late start a contestant may have: a day.
pub const MAX_START_OFFSET_SECONDS: i32 = 86_400;

/// The most extra time a contestant may have: a day.
pub const MAX_EXTRA_SECONDS: i32 = 86_400;

/// The most contestants one time adjustment names: a whole roster.
pub const TIME_ADJUSTMENT_MAX_PARTICIPANTS: usize = BULK_ENROLL_USERNAMES_MAX;

/// The longest reason a pause of the contest keeps, in characters.
pub const PAUSE_REASON_MAX_CHARS: usize = 500;

/// The longest reason a time adjustment keeps, in characters.
pub const TIME_ADJUSTMENT_REASON_MAX_CHARS: usize = 500;

/// A change to contestants' own time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TimeChange {
    /// Gives `seconds` more extra time (a negative amount takes some back,
    /// never below none).
    AddExtraTime {
        #[schema(example = 300)]
        seconds: i32,
    },
    /// Sets the extra time to `seconds`, from 0 to 86400.
    SetExtraTime {
        #[schema(example = 300)]
        seconds: i32,
    },
    /// Sets how late they start to `seconds`, from 0 to 86400. They get the
    /// full length from their own start. Only before they have submitted or
    /// run code, and the start must come before the contest's end.
    SetLateStart {
        #[schema(example = 900)]
        seconds: i32,
    },
    /// Stops their clock now: they cannot submit or run code, and their end
    /// and every later contest time of theirs move with the pause.
    Pause,
    /// Starts their clock again.
    Resume,
}

impl TimeChange {
    /// Whether the change sets a contestant's clock apart from the contest's
    /// (a pause, a late start, extra time), rather than bringing it back.
    pub fn times_apart(&self) -> bool {
        match *self {
            Self::AddExtraTime { seconds }
            | Self::SetExtraTime { seconds }
            | Self::SetLateStart { seconds } => seconds > 0,
            Self::Pause => true,
            Self::Resume => false,
        }
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct AdjustParticipantTimeRequest {
    /// The contestants to change, at most a whole roster. With several, a
    /// pause skips those already paused and a resume those who are not.
    #[schema(example = json!([7, 9]))]
    pub user_ids: Vec<i32>,
    pub change: TimeChange,
    /// Why, kept in the log; at most 500 characters.
    #[serde(default)]
    #[schema(example = "Machine failure at B12")]
    pub reason: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct AdjustParticipantTimeResponse {
    /// How many contestants the change moved.
    #[schema(example = 2)]
    pub changed: usize,
    /// Every contestant named, as they are now.
    pub participants: Vec<ContestParticipantResponse>,
}

/// What one time adjustment did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimeAdjustmentKind {
    LateStart,
    ExtraTime,
    Pause,
    Resume,
}

impl TimeAdjustmentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TimeAdjustmentKind::LateStart => "late_start",
            TimeAdjustmentKind::ExtraTime => "extra_time",
            TimeAdjustmentKind::Pause => "pause",
            TimeAdjustmentKind::Resume => "resume",
        }
    }

    pub fn parse(kind: &str) -> Option<Self> {
        Some(match kind {
            "late_start" => TimeAdjustmentKind::LateStart,
            "extra_time" => TimeAdjustmentKind::ExtraTime,
            "pause" => TimeAdjustmentKind::Pause,
            "resume" => TimeAdjustmentKind::Resume,
            _ => return None,
        })
    }
}

/// One entry of a contest's time adjustment log.
#[derive(Serialize, utoipa::ToSchema)]
pub struct TimeAdjustmentResponse {
    #[schema(example = 1)]
    pub id: i64,
    #[schema(example = 7)]
    pub user_id: i32,
    #[schema(example = "alice_wonder")]
    pub username: String,
    pub display_name: String,
    pub kind: TimeAdjustmentKind,
    /// The late start or extra time before, in seconds; `None` for a pause
    /// or resume.
    #[schema(example = 0)]
    pub before_seconds: Option<i32>,
    /// The late start or extra time after, in seconds.
    #[schema(example = 300)]
    pub after_seconds: Option<i32>,
    pub reason: String,
    /// Who made it; `None` once their account is gone.
    pub actor_username: Option<String>,
    #[schema(example = "2025-10-01T13:05:00Z")]
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct TimeAdjustmentListResponse {
    pub data: Vec<TimeAdjustmentResponse>,
    pub pagination: broccoli_api_types::shared::Pagination,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TimeAdjustmentQuery {
    #[param(example = 1)]
    pub page: Option<u64>,
    #[param(example = 20)]
    pub per_page: Option<u64>,
    /// Only this contestant's adjustments.
    #[param(example = 7)]
    pub user_id: Option<i32>,
}

/// The longest reason a disqualification or reinstatement keeps, in
/// characters.
pub const DISQUALIFICATION_REASON_MAX_CHARS: usize = 500;

/// The most contestants one disqualification names: a whole roster.
pub const DISQUALIFICATION_MAX_PARTICIPANTS: usize = BULK_ENROLL_USERNAMES_MAX;

/// A contestant's standing disqualification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct ParticipantDisqualification {
    /// Why, as the organizers gave it.
    #[schema(example = "Copied code on problem B (similarity review)")]
    pub reason: String,
    #[schema(example = "2025-10-01T14:05:00Z")]
    pub disqualified_at: DateTime<Utc>,
    /// Who disqualified them; `None` once their account is gone.
    #[schema(example = "judge_li")]
    pub disqualified_by: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct DisqualifyParticipantsRequest {
    /// The contestants to change, at most a whole roster. Contestants already
    /// in the state asked for are left as they are.
    #[schema(example = json!([7, 9]))]
    pub user_ids: Vec<i32>,
    /// `true` disqualifies them, `false` reinstates them.
    #[schema(example = true)]
    pub disqualified: bool,
    /// Why, kept in the log and, for a disqualification, shown to organizers
    /// beside the contestant. Required, at most 500 characters.
    #[schema(example = "Copied code on problem B (similarity review)")]
    pub reason: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DisqualifyParticipantsResponse {
    /// How many contestants the change moved.
    #[schema(example = 2)]
    pub changed: usize,
    /// Every contestant named, as they are now.
    pub participants: Vec<DisqualificationStatus>,
}

/// One contestant's disqualification state.
#[derive(Serialize, utoipa::ToSchema)]
pub struct DisqualificationStatus {
    #[schema(example = 7)]
    pub user_id: i32,
    #[schema(example = "alice_wonder")]
    pub username: String,
    pub display_name: String,
    /// Set while they are disqualified.
    pub disqualification: Option<ParticipantDisqualification>,
}

/// What one entry of the disqualification log did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DisqualificationAction {
    Disqualify,
    Reinstate,
}

impl DisqualificationAction {
    pub fn of(disqualified: bool) -> Self {
        if disqualified {
            Self::Disqualify
        } else {
            Self::Reinstate
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disqualify => "disqualify",
            Self::Reinstate => "reinstate",
        }
    }

    pub fn parse(action: &str) -> Option<Self> {
        Some(match action {
            "disqualify" => Self::Disqualify,
            "reinstate" => Self::Reinstate,
            _ => return None,
        })
    }
}

/// One entry of a contest's disqualification log.
#[derive(Serialize, utoipa::ToSchema)]
pub struct DisqualificationLogEntry {
    #[schema(example = 1)]
    pub id: i64,
    #[schema(example = 7)]
    pub user_id: i32,
    #[schema(example = "alice_wonder")]
    pub username: String,
    pub display_name: String,
    pub action: DisqualificationAction,
    pub reason: String,
    /// Who made it; `None` once their account is gone.
    pub actor_username: Option<String>,
    #[schema(example = "2025-10-01T14:05:00Z")]
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DisqualificationLogResponse {
    pub data: Vec<DisqualificationLogEntry>,
    pub pagination: broccoli_api_types::shared::Pagination,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DisqualificationLogQuery {
    #[param(example = 1)]
    pub page: Option<u64>,
    #[param(example = 20)]
    pub per_page: Option<u64>,
    /// Only this contestant's entries.
    #[param(example = 7)]
    pub user_id: Option<i32>,
}

/// The longest room, seat or machine name a participant may be given.
pub const SEAT_FIELD_MAX_CHARS: usize = 64;

/// The most participants one seat plan names: a whole roster.
pub const SEAT_PLAN_MAX: usize = BULK_ENROLL_USERNAMES_MAX;

/// Where one contestant sits. A field left out keeps what is stored; a null
/// or blank one clears it.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct SetParticipantSeatRequest {
    #[serde(default, deserialize_with = "double_option")]
    #[schema(example = "Hall B")]
    pub room: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(example = "B12")]
    pub seat: Option<Option<String>>,
    /// The hostname of the machine the contestant uses.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(example = "lab-b-12")]
    pub machine: Option<Option<String>>,
}

/// Which of a team's pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TeamImageKind {
    /// The logo of the school or organisation the team comes from.
    Logo,
    /// A photo of the team.
    Photo,
}

/// What `setTeamImages` set.
#[derive(Serialize, utoipa::ToSchema)]
pub struct SetTeamImagesResponse {
    /// The picture's content hash, for `getTeamImage`.
    #[schema(example = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08")]
    pub hash: String,
    /// How many enrolled participants now have it.
    #[schema(example = 4)]
    pub updated: usize,
    /// The user ids the request names that are not enrolled in the contest,
    /// in request order.
    pub not_enrolled: Vec<i32>,
}

/// The longest organization a participant may have.
pub const ORGANIZATION_MAX_CHARS: usize = 128;

/// The longest short name a participant may have: it is for tight columns.
pub const SHORT_NAME_MAX_CHARS: usize = 32;

/// The longest pronunciation a participant may have.
pub const PRONUNCIATION_MAX_CHARS: usize = 128;

/// A team's profile: where it comes from and how it is named and said. A
/// field left out keeps what is stored; a null or blank one clears it.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct SetParticipantProfileRequest {
    /// The school or organisation the team comes from, at most 128
    /// characters.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(example = "Tsinghua University")]
    pub organization: Option<Option<String>>,
    /// The team's name where its full one does not fit, at most 32
    /// characters.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(example = "THU-1")]
    pub short_name: Option<Option<String>>,
    /// How to say the team's name, at most 128 characters.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(example = "ching-hwa one")]
    pub pronunciation: Option<Option<String>>,
}

/// A profile field as stored: trimmed, `None` when blank, at most `max`
/// characters and no control characters.
fn normalize_text_field(
    value: Option<&str>,
    field: &str,
    max: usize,
) -> Result<Option<String>, AppError> {
    let Some(trimmed) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    if trimmed.chars().count() > max {
        return Err(AppError::Validation(format!(
            "'{field}' must be at most {max} characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::Validation(format!(
            "'{field}' must not contain control characters"
        )));
    }
    Ok(Some(trimmed.to_string()))
}

/// The longest member name a participant may list.
pub const MEMBER_NAME_MAX_CHARS: usize = 64;

/// The most members a participant may list.
pub const MEMBERS_MAX: usize = 10;

/// The people a contest account stands for, a team's members, in order. A
/// blank name is dropped; an empty list clears them.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct SetParticipantMembersRequest {
    #[schema(example = json!(["Alice Wang", "Bob Li"]))]
    pub members: Vec<String>,
}

/// Members as stored: each name trimmed, blank ones dropped, at most
/// [`MEMBERS_MAX`] of at most [`MEMBER_NAME_MAX_CHARS`] characters each, and
/// no control characters.
pub fn normalize_members(members: &[String]) -> Result<Vec<String>, AppError> {
    let names: Vec<String> = members
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    if names.len() > MEMBERS_MAX {
        return Err(AppError::Validation(format!(
            "'members' must list at most {MEMBERS_MAX} names"
        )));
    }
    for name in &names {
        if name.chars().count() > MEMBER_NAME_MAX_CHARS {
            return Err(AppError::Validation(format!(
                "Each of 'members' must be at most {MEMBER_NAME_MAX_CHARS} characters"
            )));
        }
        if name.chars().any(char::is_control) {
            return Err(AppError::Validation(
                "'members' must not contain control characters".into(),
            ));
        }
    }
    Ok(names)
}

/// A room, seat or machine as stored: trimmed, and `None` when blank.
pub fn normalize_seat_field(value: Option<&str>, field: &str) -> Result<Option<String>, AppError> {
    normalize_text_field(value, field, SEAT_FIELD_MAX_CHARS)
}

/// A text field a request may leave out, as stored: `None` when it is left
/// out, which keeps the stored value, `Some(None)` when it is null or blank,
/// which clears it.
pub fn normalize_given_field(
    value: &Option<Option<String>>,
    field: &str,
    max: usize,
) -> Result<Option<Option<String>>, AppError> {
    value
        .as_ref()
        .map(|value| normalize_text_field(value.as_deref(), field, max))
        .transpose()
}

/// One seat plan row as the seating statement reads it: the username trimmed,
/// each field it gives normalized as stored. A field left out is absent from
/// the JSON, which is how the statement knows to keep the stored value.
#[derive(Serialize)]
pub struct SeatRow {
    #[serde(skip)]
    pub username: String,
    /// The username's key (`user::username_key`).
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seat: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<Option<String>>,
    /// Empty clears them: the column is never null.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organization: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_name: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pronunciation: Option<Option<String>>,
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
        if !seen.insert(key.clone()) {
            return Err(AppError::Validation(format!(
                "Duplicate username: '{}'",
                entry.username.trim()
            )));
        }
        rows.push(SeatRow {
            username: entry.username.trim().to_string(),
            key,
            room: normalize_given_field(&entry.room, "room", SEAT_FIELD_MAX_CHARS)?,
            seat: normalize_given_field(&entry.seat, "seat", SEAT_FIELD_MAX_CHARS)?,
            machine: normalize_given_field(&entry.machine, "machine", SEAT_FIELD_MAX_CHARS)?,
            members: entry
                .members
                .as_ref()
                .map(|members| normalize_members(members.as_deref().unwrap_or_default()))
                .transpose()?,
            organization: normalize_given_field(
                &entry.organization,
                "organization",
                ORGANIZATION_MAX_CHARS,
            )?,
            short_name: normalize_given_field(
                &entry.short_name,
                "short_name",
                SHORT_NAME_MAX_CHARS,
            )?,
            pronunciation: normalize_given_field(
                &entry.pronunciation,
                "pronunciation",
                PRONUNCIATION_MAX_CHARS,
            )?,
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
    pub public_results: bool,
    pub contest_type: Option<String>,
    pub pauses: broccoli_server_sdk::types::ContestPauses,
    pub latest_overtime_ms: i64,
    pub held_since_ms: Option<i64>,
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
            self.overtime(),
            now,
        )
    }

    fn overtime(&self) -> crate::utils::contest::Overtime {
        crate::utils::contest::Overtime {
            latest_overtime_ms: self.latest_overtime_ms,
            held_since_ms: self.held_since_ms,
        }
    }

    /// The list item, with the contest's phase at `now`, what keeps its type
    /// from being served (`crate::plugin_lifecycle::contest_type_outage`) and,
    /// when the viewer is a participant with their own `time`, their own
    /// window (the rule of [`contest_window`]).
    pub fn into_item(
        self,
        now: DateTime<Utc>,
        plugin_outage: Option<broccoli_api_types::visibility::PluginOutage>,
        time: Option<&broccoli_server_sdk::types::ParticipantTime>,
    ) -> ContestListItem {
        let phase = self.phase(now);
        let clock = crate::utils::contest::clock_of(self.start_time, self.end_time, &self.pauses);
        let timeline = timeline_of(&clock, self.overtime(), now);
        let my_window = time.map(|time| window_of(&clock, time));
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
            public_results,
            contest_type,
            pauses: _,
            latest_overtime_ms: _,
            held_since_ms: _,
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
            public_results,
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
    let timeline = contest_timeline(&m, now);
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
        public_results: m.public_results,
        contest_type: m.contest_type,
        created_at: m.created_at,
        updated_at: m.updated_at,
        phase,
        timeline,
        pause_reason,
        plugin_outage,
    })
}

/// The contest's [`ContestTimeline`] as of `now`: its end moved by every
/// finished pause, the pause going on, if any, and when it closes for its
/// last contestant.
pub fn contest_timeline(m: &crate::entity::contest::Model, now: DateTime<Utc>) -> ContestTimeline {
    timeline_of(
        &crate::utils::contest::clock(m),
        crate::utils::contest::overtime(m),
        now,
    )
}

/// The [`ContestTimeline`] of a contest on `clock` with `overtime`: the one
/// rule the contest and the contest list both answer with.
fn timeline_of(
    clock: &broccoli_server_sdk::types::ContestClock,
    overtime: crate::utils::contest::Overtime,
    now: DateTime<Utc>,
) -> ContestTimeline {
    let paused_since = clock.open_pause().map(|p| p.started_ms);
    let ends_at = ends_at_ms(clock);
    ContestTimeline {
        ends_at: from_ms(ends_at),
        paused_since: paused_since.map(from_ms),
        closes_at: from_ms(ends_at + overtime.at(now).num_milliseconds()),
        held_since: overtime.held_since_ms.map(from_ms),
    }
}

/// The window of a contestant in `m` with their own `time`
/// (`crate::utils::contest::participant_window` is its rule).
pub fn contest_window(
    m: &crate::entity::contest::Model,
    time: &broccoli_server_sdk::types::ParticipantTime,
) -> ContestWindow {
    window_of(&crate::utils::contest::clock(m), time)
}

/// The window the contest `clock` gives a contestant with their own `time`:
/// from their start until their end moved by the finished pauses, and
/// since when they are paused alone, while they are.
fn window_of(
    clock: &broccoli_server_sdk::types::ContestClock,
    time: &broccoli_server_sdk::types::ParticipantTime,
) -> ContestWindow {
    let own = clock.for_participant(time);
    ContestWindow {
        starts_at: from_ms(own.start_ms),
        ends_at: from_ms(ends_at_ms(&own)),
        paused_since: time
            .pauses
            .iter()
            .find(|p| p.ended_ms.is_none())
            .map(|p| from_ms(p.started_ms)),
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
    validate_contest_description(&req.description)?;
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
    if let Some(ref description) = req.description {
        validate_contest_description(description)?;
    }
    Ok(())
}

/// A contest needs no description: one may still be on its way when the
/// contest is made.
fn validate_contest_description(description: &str) -> Result<(), AppError> {
    if description.len() > 1_000_000 {
        return Err(AppError::Validation(
            "Description must be at most 1MB".into(),
        ));
    }
    Ok(())
}

/// The longest label a problem may have in a contest, in characters.
pub const PROBLEM_LABEL_MAX_CHARS: usize = 10;

fn problem_label_refused() -> AppError {
    AppError::Validation(format!(
        "Label must be 1-{PROBLEM_LABEL_MAX_CHARS} characters"
    ))
}

pub fn validate_add_contest_problem(req: &AddContestProblemRequest) -> Result<(), AppError> {
    let label = req.label.trim();
    if label.is_empty() || label.chars().count() > PROBLEM_LABEL_MAX_CHARS {
        return Err(problem_label_refused());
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
        if label.is_empty() || label.chars().count() > PROBLEM_LABEL_MAX_CHARS {
            return Err(problem_label_refused());
        }
    }
    validate_optional_position(req.position)
}

/// The most participants one batch change reaches: a whole roster.
pub const PARTICIPANT_BATCH_MAX: usize = BULK_ENROLL_USERNAMES_MAX;

/// Who a batch change reaches.
#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum ParticipantBatchTargets {
    /// Users by username, as pasted from a list or a CSV column.
    Usernames { usernames: Vec<String> },
    /// Users by id, as picked in the roster.
    UserIds { user_ids: Vec<i32> },
    /// Everyone the roster search finds: for an enrolment, every active
    /// account whose username or display name contains `search` (which must
    /// not be blank); for any other action, every participant the roster page
    /// lists for the same search (blank: everyone) and filters.
    Search {
        search: String,
        #[serde(flatten)]
        filters: RosterFilters,
    },
}

/// What a batch change does to each participant it reaches.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ParticipantBatchAction {
    /// Enrol them in the contest.
    Enroll,
    /// Remove them from the contest. A participant who has submitted or run
    /// code in it, or whose own time was changed, is kept: removing them
    /// would erase their results and their time log.
    Unenroll,
    /// Set where they sit, room and seat alike. A blank field clears it.
    /// Clearing both clears their machine too: it stays at the desk they
    /// leave, for the next team there. Otherwise they keep it.
    SetSeat {
        room: Option<String>,
        seat: Option<String>,
    },
    /// Move them to a room, keeping their seats and machines. A blank room
    /// clears it.
    MoveRoom { room: Option<String> },
}

/// A batch change, previewed with `dry_run` or applied.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct ParticipantBatchRequest {
    pub targets: ParticipantBatchTargets,
    pub action: ParticipantBatchAction,
    /// Only work out what the change would do, and change nothing.
    #[serde(default)]
    pub dry_run: bool,
}

/// Whether to only preview an undo.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct UndoParticipantBatchRequest {
    #[serde(default)]
    pub dry_run: bool,
}

/// Where an enrolled participant sits, and at which machine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ParticipantPlacement {
    #[schema(example = "Hall B")]
    pub room: Option<String>,
    #[schema(example = "B12")]
    pub seat: Option<String>,
    /// The hostname of the machine they use.
    #[schema(example = "lab-b-12")]
    pub machine: Option<String>,
}

/// A user a batch change reached.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
pub struct ParticipantBatchUser {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
}

/// One participant a batch change changes: `before` and `after` are where
/// they sit, `None` when they are not enrolled.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
pub struct ParticipantBatchChange {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub before: Option<ParticipantPlacement>,
    pub after: Option<ParticipantPlacement>,
}

/// Why a batch change leaves a participant it reached as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ParticipantBatchKeptReason {
    /// A seat change for someone not enrolled.
    NotEnrolled,
    /// An unenrolment of someone who submitted or ran code in the contest,
    /// or whose own time was changed.
    HasActivity,
    /// An enrolment of a deleted account.
    AccountDeleted,
    /// An undone unenrolment of someone enrolled again since.
    AlreadyEnrolled,
    /// An undone seat or room change of someone whose room, seat or machine
    /// was changed again since.
    MovedSince,
}

/// A participant a batch change reached but leaves as they are, and why.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
pub struct ParticipantBatchKept {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    pub reason: ParticipantBatchKeptReason,
}

/// What a batch change does (with `dry_run`) or did.
#[derive(Serialize, utoipa::ToSchema)]
pub struct ParticipantBatchResponse {
    /// Whether the change was made; `false` for a preview.
    pub applied: bool,
    /// The batch, when it was applied and changed anyone: undo it by this id.
    pub batch_id: Option<i64>,
    /// Every participant it changes, with where they sit before and after.
    pub changes: Vec<ParticipantBatchChange>,
    /// Everyone it reached who is already as it would leave them.
    pub unchanged: Vec<ParticipantBatchUser>,
    /// Everyone it reached but leaves as they are, and why.
    pub kept: Vec<ParticipantBatchKept>,
    /// Usernames that name no active account, in request order.
    pub not_found: Vec<String>,
}

/// One batch change in a contest's history.
#[derive(Serialize, utoipa::ToSchema)]
pub struct ParticipantBatchSummary {
    pub id: i64,
    /// What it did; `None` for an undo, which names its batch in `undoes`.
    pub action: Option<ParticipantBatchAction>,
    pub changed: i32,
    pub actor_username: Option<String>,
    pub undoes: Option<i64>,
    pub undone_by: Option<i64>,
    /// Whether it can still be undone: it changed someone and was not undone.
    pub can_undo: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ParticipantBatchListResponse {
    pub data: Vec<ParticipantBatchSummary>,
    pub pagination: broccoli_api_types::shared::Pagination,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ParticipantBatchQuery {
    #[param(example = 1)]
    pub page: Option<u64>,
    #[param(example = 20)]
    pub per_page: Option<u64>,
}

/// The action with its room and seat as stored: trimmed, `None` when blank.
pub fn normalize_batch_action(
    action: ParticipantBatchAction,
) -> Result<ParticipantBatchAction, AppError> {
    Ok(match action {
        ParticipantBatchAction::SetSeat { room, seat } => ParticipantBatchAction::SetSeat {
            room: normalize_seat_field(room.as_deref(), "room")?,
            seat: normalize_seat_field(seat.as_deref(), "seat")?,
        },
        ParticipantBatchAction::MoveRoom { room } => ParticipantBatchAction::MoveRoom {
            room: normalize_seat_field(room.as_deref(), "room")?,
        },
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::desk_key;

    /// The browser's copy (`deskKey` in
    /// `packages/web/src/features/admin/seat-plan.ts`) is held to the same
    /// vectors by the web test `two spellings of one desk share a key`.
    #[test]
    fn two_spellings_of_one_desk_share_a_key() {
        for (label, key) in [
            ("A1", "a1"),
            ("A01", "a1"),
            ("A-1", "a1"),
            (" a_001 ", "a1"),
            ("Ａ１", "a1"),
            ("Ａ－０１", "a1"),
            ("A10", "a10"),
            ("A0", "a0"),
            ("A00", "a0"),
            ("1A", "1a"),
            ("1-11", "1-11"),
            ("01 / 11", "1-11"),
            ("11-1", "11-1"),
            ("111", "111"),
            ("Hall A", "halla"),
            ("hall-a", "halla"),
            ("Hall 2.3-B", "hall2-3b"),
            ("三楼 02", "三楼2"),
        ] {
            assert_eq!(desk_key(label), key, "{label:?}");
        }
    }
}

//! Contest, contest problem and participant types.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub use broccoli_types::types::ContestPhase;

use crate::shared::{Pagination, double_option};

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateContestRequest {
    #[schema(example = "Weekly Contest #42")]
    pub title: String,
    #[schema(example = "Welcome to this week's programming contest.")]
    pub description: String,
    #[schema(example = "2025-09-30T12:00:00Z")]
    pub activate_time: Option<Option<DateTime<Utc>>>,
    #[schema(example = "2025-10-01T14:00:00Z")]
    pub start_time: DateTime<Utc>,
    #[schema(example = "2025-10-01T17:00:00Z")]
    pub end_time: DateTime<Utc>,
    #[schema(example = "2025-10-02T12:00:00Z")]
    pub deactivate_time: Option<Option<DateTime<Utc>>>,
    #[schema(example = true)]
    pub is_public: bool,
    #[schema(example = false)]
    pub submissions_visible: Option<bool>,
    #[schema(example = true)]
    pub show_compile_output: Option<bool>,
    #[schema(example = true)]
    pub show_participants_list: Option<bool>,
    /// Default false: see `ContestResponse::public_results`.
    #[schema(example = false)]
    pub public_results: Option<bool>,
    /// The contest type (format) that judges this contest's submissions.
    /// Required: the server never picks one, because any "first registered"
    /// choice depends on plugin names.
    #[schema(example = "my-contest-type")]
    pub contest_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CopyContestRequest {
    #[schema(example = "Weekly Contest #43")]
    pub title: String,
    /// When the copy starts. Its other times keep their distance from it.
    #[schema(example = "2025-10-08T14:00:00Z")]
    pub start_time: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CopyContestResponse {
    pub contest: ContestResponse,
    /// Ids of the plugins with secrets in their settings, which the copy has
    /// none of until someone sets them.
    #[schema(example = json!(["my-plugin"]))]
    pub secrets_unset: Vec<String>,
    /// Ids of the plugins with settings the copy does not have, because this
    /// server does not serve the plugin that declares them.
    #[schema(example = json!([]))]
    pub settings_left_out: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AddContestProblemRequest {
    #[schema(example = 1)]
    pub problem_id: i32,
    #[schema(example = "A")]
    pub label: String,
    #[schema(example = 0)]
    pub position: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ContestResponse {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = "Weekly Contest #42")]
    pub title: String,
    #[schema(example = "Welcome to this week's contest.")]
    pub description: String,
    #[schema(example = "2025-09-30T12:00:00Z")]
    pub activate_time: Option<DateTime<Utc>>,
    #[schema(example = "2025-10-01T14:00:00Z")]
    pub start_time: DateTime<Utc>,
    #[schema(example = "2025-10-01T17:00:00Z")]
    pub end_time: DateTime<Utc>,
    #[schema(example = "2025-10-02T12:00:00Z")]
    pub deactivate_time: Option<DateTime<Utc>>,
    #[schema(example = true)]
    pub is_public: bool,
    #[schema(example = false)]
    pub submissions_visible: bool,
    #[schema(example = true)]
    pub show_compile_output: bool,
    #[schema(example = true)]
    pub show_participants_list: bool,
    /// Whether anyone, signed in or not, may read the contest's results:
    /// its title, clock and every plugin route declared with
    /// `access = "spectator"`, such as a scoreboard. The plugin still decides
    /// what such a route shows, a frozen or private board included.
    #[schema(example = false)]
    pub public_results: bool,
    #[schema(example = "my-contest-type")]
    pub contest_type: Option<String>,
    #[schema(example = "2025-09-25T10:00:00Z")]
    pub created_at: DateTime<Utc>,
    #[schema(example = "2025-09-25T10:30:00Z")]
    pub updated_at: DateTime<Utc>,
    /// Where the contest is now, on the server's clock. Clients render this
    /// rather than comparing the timeline with their own clock.
    pub phase: ContestPhase,
    /// The contest's clock with its pauses: when it ends and whether it is
    /// paused. Countdowns read this, never `end_time`.
    pub timeline: ContestTimeline,
    /// While the contest is paused, the reason its organizers gave, shown
    /// to everyone who can read the contest. `None` when they gave none.
    #[serde(default)]
    #[schema(example = json!(null))]
    pub pause_reason: Option<String>,
    /// Set while the plugin that provides the contest's type cannot serve it:
    /// submissions are refused and its results are unavailable.
    pub plugin_outage: Option<crate::visibility::PluginOutage>,
}

/// A contest's clock, with its pauses taken into account
/// (`broccoli_types::ContestClock`). The server always sends every field; a
/// client reading a server from before start offsets, which sends no
/// `closes_at`, reads it as `ends_at` (nobody starts late there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(from = "ContestTimelineWire")]
pub struct ContestTimeline {
    /// When the contest ends unless it is paused again: `end_time` moved by
    /// every finished pause. While it is paused, its end moves with the
    /// pause, and the contest time left is `ends_at - paused_since`.
    #[schema(example = "2025-10-01T17:20:00Z")]
    pub ends_at: DateTime<Utc>,
    /// Since when the contest is paused, while it is.
    #[schema(example = json!(null))]
    pub paused_since: Option<DateTime<Utc>>,
    /// When the contest stops running unless it is paused again: `ends_at`
    /// moved by the most any contestant runs past it (a late start, extra
    /// time, a pause of their own), so the contest runs until every
    /// contestant has had their full time. Equal to `ends_at` when everyone
    /// is timed as the contest. Each contestant's own window is in
    /// `getContestMyInfo`.
    #[schema(example = "2025-10-01T17:20:00Z")]
    pub closes_at: DateTime<Utc>,
    /// Since when a contestant an organizer paused alone has held the
    /// contest open, while one is: `closes_at` moves with the pause, so the
    /// contest runs until they are resumed.
    #[schema(example = json!(null))]
    pub held_since: Option<DateTime<Utc>>,
}

/// [`ContestTimeline`] as it arrives, `closes_at` optional.
#[derive(Deserialize)]
struct ContestTimelineWire {
    ends_at: DateTime<Utc>,
    #[serde(default)]
    paused_since: Option<DateTime<Utc>>,
    #[serde(default)]
    closes_at: Option<DateTime<Utc>>,
    #[serde(default)]
    held_since: Option<DateTime<Utc>>,
}

impl From<ContestTimelineWire> for ContestTimeline {
    fn from(w: ContestTimelineWire) -> Self {
        ContestTimeline {
            ends_at: w.ends_at,
            paused_since: w.paused_since,
            closes_at: w.closes_at.unwrap_or(w.ends_at),
            held_since: w.held_since,
        }
    }
}

/// One pause of a contest, with who paused and resumed it and why: the
/// record organizers read.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ContestPauseResponse {
    #[schema(example = 3)]
    pub id: i64,
    #[schema(example = "2025-10-01T15:10:00Z")]
    pub started_at: DateTime<Utc>,
    /// `None` while the pause goes on.
    #[schema(example = "2025-10-01T15:30:00Z")]
    pub ended_at: Option<DateTime<Utc>>,
    pub paused_by: Option<i32>,
    pub resumed_by: Option<i32>,
    #[schema(example = "Judging outage")]
    pub reason: String,
}

/// A pause request.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PauseContestRequest {
    /// Why the contest is paused, kept with the pause and shown to everyone
    /// who can read the contest until it resumes. Optional.
    #[serde(default)]
    #[schema(example = "Judging outage")]
    pub reason: String,
}

/// One contest in a contest list. The server always sends `timeline`; a
/// client reading a server from before it, which sends none, reads the
/// contest's own times, unpaused, with nobody starting late.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(from = "ContestListItemWire")]
pub struct ContestListItem {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = "Weekly Contest #42")]
    pub title: String,
    #[schema(example = "2025-09-30T12:00:00Z")]
    pub activate_time: Option<DateTime<Utc>>,
    #[schema(example = "2025-10-01T14:00:00Z")]
    pub start_time: DateTime<Utc>,
    #[schema(example = "2025-10-01T17:00:00Z")]
    pub end_time: DateTime<Utc>,
    #[schema(example = "2025-10-02T12:00:00Z")]
    pub deactivate_time: Option<DateTime<Utc>>,
    #[schema(example = true)]
    pub is_public: bool,
    #[schema(example = false)]
    pub submissions_visible: bool,
    #[schema(example = true)]
    pub show_compile_output: bool,
    #[schema(example = true)]
    pub show_participants_list: bool,
    /// Whether anyone, signed in or not, may read the contest's results:
    /// its title, clock and every plugin route declared with
    /// `access = "spectator"`, such as a scoreboard. The plugin still decides
    /// what such a route shows, a frozen or private board included.
    #[schema(example = false)]
    pub public_results: bool,
    #[schema(example = "my-contest-type")]
    pub contest_type: Option<String>,
    #[schema(example = "2025-09-25T10:00:00Z")]
    pub created_at: DateTime<Utc>,
    #[schema(example = "2025-09-25T10:30:00Z")]
    pub updated_at: DateTime<Utc>,
    /// Where the contest is now, on the server's clock.
    pub phase: ContestPhase,
    /// The contest's clock with its pauses, as `ContestResponse::timeline`:
    /// a list shows `ends_at`, never `end_time`, so a paused contest reads
    /// its moved end.
    pub timeline: ContestTimeline,
    /// The viewer's own window when they are a participant, as
    /// `getContestMyInfo` gives it: a late starter's start and end, each
    /// moved by the pauses. A list shows it in place of the contest's.
    pub my_window: Option<ContestWindow>,
    /// Set while the plugin that provides the contest's type cannot serve it:
    /// submissions are refused and its results are unavailable.
    pub plugin_outage: Option<crate::visibility::PluginOutage>,
}

/// [`ContestListItem`] as it arrives, `timeline` and `my_window` optional.
#[derive(Deserialize)]
struct ContestListItemWire {
    id: i32,
    title: String,
    activate_time: Option<DateTime<Utc>>,
    start_time: DateTime<Utc>,
    end_time: DateTime<Utc>,
    deactivate_time: Option<DateTime<Utc>>,
    is_public: bool,
    submissions_visible: bool,
    show_compile_output: bool,
    show_participants_list: bool,
    public_results: bool,
    contest_type: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    phase: ContestPhase,
    #[serde(default)]
    timeline: Option<ContestTimeline>,
    #[serde(default)]
    my_window: Option<ContestWindow>,
    plugin_outage: Option<crate::visibility::PluginOutage>,
}

impl From<ContestListItemWire> for ContestListItem {
    fn from(w: ContestListItemWire) -> Self {
        ContestListItem {
            timeline: w.timeline.unwrap_or(ContestTimeline {
                ends_at: w.end_time,
                paused_since: None,
                closes_at: w.end_time,
                held_since: None,
            }),
            id: w.id,
            title: w.title,
            activate_time: w.activate_time,
            start_time: w.start_time,
            end_time: w.end_time,
            deactivate_time: w.deactivate_time,
            is_public: w.is_public,
            submissions_visible: w.submissions_visible,
            show_compile_output: w.show_compile_output,
            show_participants_list: w.show_participants_list,
            public_results: w.public_results,
            contest_type: w.contest_type,
            created_at: w.created_at,
            updated_at: w.updated_at,
            phase: w.phase,
            my_window: w.my_window,
            plugin_outage: w.plugin_outage,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ContestListResponse {
    pub data: Vec<ContestListItem>,
    pub pagination: Pagination,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ContestProblemResponse {
    #[schema(example = 1)]
    pub contest_id: i32,
    #[schema(example = 5)]
    pub problem_id: i32,
    #[schema(example = "A")]
    pub label: String,
    #[schema(example = 0)]
    pub position: i32,
    /// `None` while `withheld` is set.
    #[schema(example = "Two Sum")]
    pub problem_title: Option<String>,
    /// Set when what the problem holds is left out of this row.
    pub withheld: Option<crate::visibility::Withheld>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ContestUserContextResponse {
    #[schema(example = 1)]
    pub contest_id: i32,
    #[schema(example = 7)]
    pub user_id: i32,
    #[schema(example = false)]
    pub is_registered: bool,
    #[schema(example = "2025-09-30T12:00:00Z")]
    pub registered_at: Option<DateTime<Utc>>,
    /// How late this contestant starts, in seconds; 0 when they start with
    /// everyone else.
    #[schema(example = 0)]
    pub start_offset_seconds: i32,
    /// Extra time this contestant gets at the end, in seconds.
    #[schema(example = 0)]
    #[serde(default)]
    pub extra_seconds: i32,
    /// This contestant's own window, while they are registered: from their
    /// start (the contest's start moved by their late start) until they have
    /// run the contest's full length and their extra time, moved by every
    /// finished pause after their start, the contest's and their own. While
    /// either is paused, the end moves with the pause.
    pub window: Option<ContestWindow>,
}

/// One contestant's own submit window (`ContestUserContextResponse::window`).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ContestWindow {
    #[schema(example = "2025-10-01T12:20:00Z")]
    pub starts_at: DateTime<Utc>,
    #[schema(example = "2025-10-01T17:20:00Z")]
    pub ends_at: DateTime<Utc>,
    /// Since when an organizer has paused this contestant alone, while they
    /// are; their time left is `ends_at - paused_since`.
    #[schema(example = json!(null))]
    #[serde(default)]
    pub paused_since: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateUserEntry {
    #[schema(example = "charlie")]
    pub username: String,
    pub display_name: Option<String>,
    #[schema(example = "custom_pass123")]
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkAddParticipantsRequest {
    #[serde(default)]
    pub usernames: Vec<String>,
    #[serde(default)]
    pub create_users: Vec<CreateUserEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkParticipantAdded {
    #[schema(example = 5)]
    pub user_id: i32,
    #[schema(example = "alice")]
    pub username: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkParticipantCreated {
    #[schema(example = 12)]
    pub user_id: i32,
    #[schema(example = "charlie")]
    pub username: String,
    pub display_name: String,
    #[schema(example = "aB3$kLm9xQ2z")]
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkAddParticipantsResponse {
    pub added: Vec<BulkParticipantAdded>,
    pub created: Vec<BulkParticipantCreated>,
    pub already_enrolled: Vec<BulkParticipantAdded>,
    pub not_found: Vec<String>,
}

/// One row of a seat plan: an enrolled contestant, by username, where they
/// sit and who they are. A field left out keeps what is stored; a null or
/// blank one clears it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SeatAssignment {
    #[schema(example = "team042")]
    pub username: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    #[schema(example = "Hall B")]
    pub room: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    #[schema(example = "B12")]
    pub seat: Option<Option<String>>,
    /// The hostname of the machine the contestant uses.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    #[schema(example = "lab-b-12")]
    pub machine: Option<Option<String>>,
    /// The team's members, in order; an empty list clears them too.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    #[schema(example = json!(["Alice Wang", "Bob Li"]))]
    pub members: Option<Option<Vec<String>>>,
    /// The school or organisation the team comes from.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    #[schema(example = "Tsinghua University")]
    pub organization: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    #[schema(example = "THU-1")]
    pub short_name: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub pronunciation: Option<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssignSeatsRequest {
    pub seats: Vec<SeatAssignment>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AssignSeatsResponse {
    /// How many enrolled contestants the plan names.
    #[schema(example = 118)]
    pub updated: usize,
    /// Usernames the plan names that are not enrolled in the contest, in
    /// request order.
    #[schema(example = json!(["team999"]))]
    pub not_enrolled: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::{ContestListItem, ContestTimeline};

    #[test]
    fn a_list_item_without_a_timeline_reads_its_own_end_unpaused() {
        let mut item = serde_json::json!({
            "id": 1,
            "title": "Weekly",
            "activate_time": null,
            "start_time": "2026-05-01T00:00:00Z",
            "end_time": "2026-05-01T03:00:00Z",
            "deactivate_time": null,
            "is_public": true,
            "submissions_visible": false,
            "show_compile_output": true,
            "show_participants_list": true,
            "public_results": false,
            "contest_type": null,
            "created_at": "2026-04-01T00:00:00Z",
            "updated_at": "2026-04-01T00:00:00Z",
            "phase": "ended",
            "plugin_outage": null,
        });
        let old: ContestListItem =
            serde_json::from_value(item.clone()).expect("an older server's list item");
        assert_eq!(old.timeline.ends_at, old.end_time);
        assert_eq!(old.timeline.closes_at, old.end_time);
        assert_eq!(old.timeline.paused_since, None);

        item["timeline"] = serde_json::json!({
            "ends_at": "2026-05-01T03:20:00Z",
            "paused_since": null,
            "closes_at": "2026-05-01T03:50:00Z",
        });
        let new: ContestListItem = serde_json::from_value(item).expect("a list item");
        assert_eq!(
            new.timeline.ends_at.to_rfc3339(),
            "2026-05-01T03:20:00+00:00"
        );
        assert_eq!(
            serde_json::to_value(&new).expect("serialize")["timeline"]["closes_at"],
            "2026-05-01T03:50:00Z"
        );
    }

    #[test]
    fn a_timeline_without_closes_at_closes_at_its_end() {
        let old: ContestTimeline =
            serde_json::from_str(r#"{"ends_at":"2026-05-01T03:00:00Z","paused_since":null}"#)
                .expect("an older server's timeline");
        assert_eq!(old.closes_at, old.ends_at);
        let new: ContestTimeline = serde_json::from_str(
            r#"{"ends_at":"2026-05-01T03:00:00Z","paused_since":null,"closes_at":"2026-05-01T03:30:00Z"}"#,
        )
        .expect("a timeline");
        assert_eq!(new.closes_at.to_rfc3339(), "2026-05-01T03:30:00+00:00");
        assert_eq!(
            serde_json::to_value(&new).expect("serialize")["closes_at"],
            "2026-05-01T03:30:00Z"
        );
    }
}

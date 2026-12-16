use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "contest_user")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub contest_id: i32,
    #[sea_orm(primary_key)]
    pub user_id: i32,
    #[sea_orm(belongs_to, from = "contest_id", to = "id")]
    pub contest: HasOne<super::contest::Entity>,
    #[sea_orm(belongs_to, from = "user_id", to = "id")]
    pub user: HasOne<super::user::Entity>,

    pub registered_at: DateTimeUtc,
    /// The room the contestant sits in at an onsite contest, if staff set one.
    #[sea_orm(column_type = "Text", nullable)]
    pub room: Option<String>,
    /// The contestant's seat (desk, table or machine name), if staff set one.
    #[sea_orm(column_type = "Text", nullable)]
    pub seat: Option<String>,
    /// The hostname of the machine the contestant uses, if staff set one
    /// (m0067).
    #[sea_orm(column_type = "Text", nullable)]
    pub machine: Option<String>,
    /// How late this contestant starts, in seconds (m0040): they get the
    /// contest's full length from their own start.
    pub start_offset_seconds: i32,
    /// Extra time this contestant gets at the end, in seconds (m0042).
    pub extra_seconds: i32,
    /// This contestant's own pauses, oldest first: the row's copy of
    /// `contest_participant_pause`, rewritten by its trigger (m0042).
    #[sea_orm(column_type = "JsonBinary")]
    pub pauses: broccoli_server_sdk::types::ContestPauses,
    /// The people this account stands for, a team's members, in roster
    /// order (m0052).
    #[sea_orm(column_type = "JsonBinary")]
    pub members: ParticipantMembers,
    /// The school or organisation the team comes from (m0056).
    #[sea_orm(column_type = "Text", nullable)]
    pub organization: Option<String>,
    /// The team's name where a full one does not fit: a tight board column,
    /// a broadcast's lower third (m0056).
    #[sea_orm(column_type = "Text", nullable)]
    pub short_name: Option<String>,
    /// How to say the team's name, for whoever announces it (m0056).
    #[sea_orm(column_type = "Text", nullable)]
    pub pronunciation: Option<String>,
    /// The content hash of the team's school logo in blob storage (m0057).
    #[sea_orm(column_type = "Text", nullable)]
    pub logo_hash: Option<String>,
    /// The content hash of the team's photo in blob storage (m0057).
    #[sea_orm(column_type = "Text", nullable)]
    pub photo_hash: Option<String>,
    /// When organizers disqualified this contestant, while they stand
    /// disqualified (m0053): their contest's type leaves them off its
    /// ranking. Set and cleared only by `services::disqualification`.
    pub disqualified_at: Option<DateTimeUtc>,
    /// Why, as the organizers gave it, while disqualified.
    #[sea_orm(column_type = "Text", nullable)]
    pub disqualified_reason: Option<String>,
    /// Who disqualified them; `None` once that account is gone.
    pub disqualified_by: Option<i32>,
}

/// The names of the people a contest account stands for, as stored: each
/// trimmed and non-blank (`models::contest::normalize_members`).
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, sea_orm::FromJsonQueryResult,
)]
#[serde(transparent)]
pub struct ParticipantMembers(pub Vec<String>);

impl Model {
    /// This contestant's own time on top of the contest's clock.
    pub fn time(&self) -> broccoli_server_sdk::types::ParticipantTime {
        broccoli_server_sdk::types::ParticipantTime {
            start_offset_ms: i64::from(self.start_offset_seconds) * 1000,
            extra_ms: i64::from(self.extra_seconds) * 1000,
            pauses: self.pauses.0.clone(),
        }
    }
}

impl ActiveModelBehavior for ActiveModel {}

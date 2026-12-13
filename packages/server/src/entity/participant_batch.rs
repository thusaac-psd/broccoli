use sea_orm::entity::prelude::*;

/// One batch change to a contest's participants (migration m0051): what it
/// did, who did it, how many participants it changed and the change that
/// reverses it. Written only by `services::participant_batch`, in the
/// transaction that makes the change.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "participant_batch")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,

    pub contest_id: i32,
    pub actor_id: Option<i32>,

    /// What staff asked for, as `models::contest::ParticipantBatchAction`;
    /// `None` for an undo, which names the batch it reversed in `undoes`.
    #[sea_orm(column_type = "JsonBinary", nullable)]
    pub action: Option<Json>,
    /// How many participants it changed.
    pub changed: i32,
    /// The change that reverses it, as `services::participant_batch::Stored`;
    /// `None` when it changed nothing.
    #[sea_orm(column_type = "JsonBinary", nullable)]
    pub undo: Option<Json>,
    /// The batch this one undid.
    pub undoes: Option<i64>,
    /// The batch that undid this one.
    pub undone_by: Option<i64>,
    pub created_at: DateTimeUtc,
}

impl ActiveModelBehavior for ActiveModel {}

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// One change to a contestant's disqualification (migration m0053): a
/// disqualification or a reinstatement, with who made it, when and why. The
/// log of every change; written only by `services::disqualification`, in the
/// transaction that makes the change.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "contest_disqualification")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,

    pub contest_id: i32,
    pub user_id: i32,

    /// `disqualify` or `reinstate`.
    #[sea_orm(column_type = "Text")]
    pub action: String,

    #[sea_orm(column_type = "Text")]
    pub reason: String,
    pub actor_id: Option<i32>,
    pub created_at: DateTimeUtc,
}

impl ActiveModelBehavior for ActiveModel {}

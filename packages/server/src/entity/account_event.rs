use sea_orm::entity::prelude::*;

/// One entry of an account's activity record (`services::account_activity`):
/// a sign-in, a failed sign-in, a sign-out, a session ended by refresh-token
/// reuse, or a session seen refreshing from a new address. Append-only; the
/// session it names may already be gone from `auth_session`.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "account_event")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,

    pub user_id: i32,

    /// What happened, an `account_activity::EventKind` wire name.
    pub kind: String,

    /// The sign-in session the event belongs to, when it belongs to one.
    pub session_id: Option<i64>,

    /// How a sign-in was made, an `account_activity::SignInVia` wire name.
    pub via: Option<String>,

    /// The client address the request came from, when the server could tell.
    pub client_addr: Option<String>,

    /// The client's `User-Agent`, cut to `account_activity::USER_AGENT_MAX`.
    pub user_agent: Option<String>,

    pub at: DateTimeUtc,

    #[sea_orm(belongs_to, from = "user_id", to = "id")]
    pub user: HasOne<super::user::Entity>,
}

impl ActiveModelBehavior for ActiveModel {}

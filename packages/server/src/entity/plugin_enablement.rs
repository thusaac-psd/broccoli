use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// Whether a plugin runs at one scope: a problem, a contest, a problem in a
/// contest, or everywhere (`plugin` scope, `ref_id` the plugin's id). The
/// most specific scope with a record decides
/// (`broccoli_server_sdk::types::decides_enabled`), and a scope without one
/// leaves it to the next scope up. It is the plugin's own record, apart from
/// its configs: one per plugin and scope, whatever namespaces it stores there.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "plugin_enablement")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub scope: String,
    #[sea_orm(primary_key)]
    pub ref_id: String,
    #[sea_orm(primary_key)]
    pub plugin_id: String,

    pub enabled: bool,

    #[sea_orm(default_expr = "Expr::current_timestamp()")]
    pub updated_at: DateTimeUtc,
}

impl ActiveModelBehavior for ActiveModel {}

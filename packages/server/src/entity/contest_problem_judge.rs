use sea_orm::entity::prelude::*;

/// A judge who answers the questions about one contest problem (migration
/// m0069). A judge with any row in a contest answers only the questions
/// about their problems and the general ones there; see
/// `services::judge_scope`.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "contest_problem_judge")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub contest_id: i32,
    #[sea_orm(primary_key, auto_increment = false)]
    pub problem_id: i32,
    #[sea_orm(primary_key, auto_increment = false)]
    pub user_id: i32,
}

impl ActiveModelBehavior for ActiveModel {}

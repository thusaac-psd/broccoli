use sea_orm_migration::prelude::*;

/// `contest.public_results`: whether anyone, signed in or not, may read the
/// contest's results through the plugin routes declared with
/// `access = "spectator"` (an external ranklist). Off for every contest, as
/// it was.
///
/// Additive (release/docs/upgrade.md): servers of the previous release never
/// read the column, and its default keeps the rows they write private, so a
/// release that adds only migrations like it rolls server by server.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0046_contest_public_results"
    }
}

const UP: &str = r#"
ALTER TABLE public.contest ADD COLUMN public_results boolean DEFAULT false NOT NULL;
"#;

const DOWN: &str = r#"
ALTER TABLE public.contest DROP COLUMN public_results;
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(DOWN).await?;
        Ok(())
    }
}

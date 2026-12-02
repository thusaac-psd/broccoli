use sea_orm_migration::prelude::*;

/// An index on `refresh_tokens.user_id`. Every refresh purges the expired
/// tokens of its user (`services::auth_tokens`). Without the index each
/// purge reads the whole table, which keeps every rotated token until it
/// expires, so a contest's refresh wave read it once per contestant.
///
/// Additive (release/docs/upgrade.md): servers of the previous release run
/// the same statements, only faster. Building it blocks sign-ins and
/// refreshes while it runs, and the table keeps a week of rotated tokens:
/// an operator of a large one builds it `CONCURRENTLY` by hand first, which
/// leaves this migration nothing to do (release/docs/upgrade.md).
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0030_refresh_tokens_user_index"
    }
}

const UP: &str = r#"
CREATE INDEX IF NOT EXISTS "idx-refresh_tokens-user_id" ON public.refresh_tokens USING btree (user_id);
"#;

const DOWN: &str = r#"
DROP INDEX IF EXISTS public."idx-refresh_tokens-user_id";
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

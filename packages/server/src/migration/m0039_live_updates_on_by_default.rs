use sea_orm_migration::prelude::*;

/// Live updates on by default (`services::live_events`): the switch's
/// default becomes on, and an install that has it off turns it on, since
/// until now it was off only because that was the default.
///
/// Additive (release/docs/upgrade.md): it changes a default and a value
/// only, so servers of the previous release keep working against it and a
/// release that adds only migrations like it rolls server by server.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0039_live_updates_on_by_default"
    }
}

const UP: &str = r#"
ALTER TABLE public.platform_setting ALTER COLUMN live_updates SET DEFAULT true;
UPDATE public.platform_setting SET live_updates = true;
"#;

const DOWN: &str = r#"
ALTER TABLE public.platform_setting ALTER COLUMN live_updates SET DEFAULT false;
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

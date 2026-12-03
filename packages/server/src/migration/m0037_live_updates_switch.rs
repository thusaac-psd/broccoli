use sea_orm_migration::prelude::*;

/// The fleet-wide live updates switch (`services::live_events`): off until an
/// admin turns it on.
///
/// Additive (release/docs/upgrade.md): a defaulted column only, so servers of
/// the previous release keep working against it and a release that adds only
/// migrations like it rolls server by server.
///
/// Idempotent: it first shipped as `m0036_live_updates_switch`, and a database
/// that applied it under that name runs it again under this one (see
/// `super::RENAMED`), finding the column already there.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0037_live_updates_switch"
    }
}

const UP: &str = r#"
ALTER TABLE public.platform_setting
    ADD COLUMN IF NOT EXISTS live_updates boolean NOT NULL DEFAULT false;
"#;

const DOWN: &str = r#"
ALTER TABLE public.platform_setting DROP COLUMN IF EXISTS live_updates;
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

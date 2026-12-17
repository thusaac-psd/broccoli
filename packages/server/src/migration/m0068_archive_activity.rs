use sea_orm_migration::prelude::*;

/// Whether an archive holds its contests' sign-in activity (account events
/// and submission addresses). Addresses are personal data, so only an
/// account holding `contest:review_activity` asks for them and downloads an
/// archive that has them.
///
/// Additive: older replicas neither read the column nor set it, and their
/// archives take the default, without activity.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0068_archive_activity"
    }
}

const UP: &str = r#"
ALTER TABLE public.contest_archive ADD COLUMN includes_activity boolean NOT NULL DEFAULT false;
"#;

const DOWN: &str = r#"
ALTER TABLE public.contest_archive DROP COLUMN includes_activity;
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

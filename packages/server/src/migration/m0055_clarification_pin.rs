use sea_orm_migration::prelude::*;

/// Pinned announcements: staff pin an announcement (an FAQ, a rule that
/// holds for the whole contest) so it stays on top of every contestant's
/// Q&A. `pinned_at` is set while the announcement is pinned, and the most
/// recently pinned comes first.
///
/// Additive: a nullable column older replicas never read.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0055_clarification_pin"
    }
}

const UP: &str = r#"
ALTER TABLE public.clarification ADD COLUMN pinned_at timestamp with time zone;
"#;

const DOWN: &str = r#"
ALTER TABLE public.clarification DROP COLUMN pinned_at;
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

use sea_orm_migration::prelude::*;

/// Where a contestant sits at an onsite contest: an optional `room` and
/// `seat` on their enrolment (`entity::contest_user::Model`). Staff read them
/// on the participants list, and plugins that route things to a desk
/// (printouts, deliveries) read them as they read every other column of
/// `contest_user`, through the plugin group's table-wide grant (m0001).
///
/// Additive: nullable columns older replicas never read or write.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0031_participant_seats"
    }
}

const UP: &str = r#"
ALTER TABLE public.contest_user ADD COLUMN room text;
ALTER TABLE public.contest_user ADD COLUMN seat text;
"#;

const DOWN: &str = r#"
ALTER TABLE public.contest_user DROP COLUMN seat;
ALTER TABLE public.contest_user DROP COLUMN room;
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

use sea_orm_migration::prelude::*;

/// The hostname of the machine a contestant uses at an onsite contest, on
/// their enrolment beside the room and seat (m0031): `machine`. Staff set it
/// from the seat plan with the rest of where a team sits, and plugins that
/// act on a contestant's machine (screen capture) read it, as they read every
/// other column of `contest_user`, through the plugin group's table-wide
/// grant (m0001).
///
/// Additive: a nullable column older replicas never read, and the rows they
/// insert leave it unset.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0067_participant_machine"
    }
}

const UP: &str = r#"
ALTER TABLE public.contest_user ADD COLUMN machine text;
"#;

const DOWN: &str = r#"
ALTER TABLE public.contest_user DROP COLUMN machine;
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

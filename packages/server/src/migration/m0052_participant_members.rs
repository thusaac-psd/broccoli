use sea_orm_migration::prelude::*;

/// `contest_user.members`: the names of the people a contest account stands
/// for, a team's members, as a JSON array of strings in roster order
/// (`entity::contest_user::ParticipantMembers`). Organizers set them from the
/// roster or per participant; contest plugins read them, as they read every
/// other column of `contest_user`, through the plugin group's table-wide
/// grant (m0001), to name a team's members on their boards.
///
/// Additive: a defaulted column older replicas never read, and the rows they
/// insert take the default, no members.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0052_participant_members"
    }
}

const UP: &str = r#"
ALTER TABLE public.contest_user ADD COLUMN members jsonb DEFAULT '[]'::jsonb NOT NULL;
"#;

const DOWN: &str = r#"
ALTER TABLE public.contest_user DROP COLUMN members;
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

use sea_orm_migration::prelude::*;

/// A contest account's team profile, beside its members (m0052):
/// `organization`, the school or organisation it comes from; `short_name`,
/// the name a tight board column or a broadcast shows; `pronunciation`, how
/// to say the team's name, for whoever announces it. Organizers set them
/// from the roster or per participant; contest plugins read them, as they
/// read every other column of `contest_user`, through the plugin group's
/// table-wide grant (m0001).
///
/// Additive: nullable columns older replicas never read, and the rows they
/// insert leave them unset.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0056_participant_profile"
    }
}

const UP: &str = r#"
ALTER TABLE public.contest_user ADD COLUMN organization text;
ALTER TABLE public.contest_user ADD COLUMN short_name text;
ALTER TABLE public.contest_user ADD COLUMN pronunciation text;
"#;

const DOWN: &str = r#"
ALTER TABLE public.contest_user DROP COLUMN pronunciation;
ALTER TABLE public.contest_user DROP COLUMN short_name;
ALTER TABLE public.contest_user DROP COLUMN organization;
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

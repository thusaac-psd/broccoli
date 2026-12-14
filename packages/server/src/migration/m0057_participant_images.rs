use sea_orm_migration::prelude::*;

/// A contest account's pictures, beside its profile (m0056): `logo_hash`,
/// the content hash of its school's logo, and `photo_hash`, of the team's
/// photo, both in blob storage. Teams of one school share a logo by sharing
/// its hash. Contest plugins read them, as they read every other column of
/// `contest_user`, through the plugin group's table-wide grant (m0001).
///
/// Additive: nullable columns older replicas never read, and the rows they
/// insert leave them unset.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0057_participant_images"
    }
}

const UP: &str = r#"
ALTER TABLE public.contest_user ADD COLUMN logo_hash text;
ALTER TABLE public.contest_user ADD COLUMN photo_hash text;
"#;

const DOWN: &str = r#"
ALTER TABLE public.contest_user DROP COLUMN photo_hash;
ALTER TABLE public.contest_user DROP COLUMN logo_hash;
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

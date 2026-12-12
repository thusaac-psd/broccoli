use sea_orm_migration::prelude::*;

/// `alert_channel.site_url`: the address its admins reach the app at, so a
/// pushed message links back to the question or report it names
/// (`services::alert_channels`).
///
/// Additive: a nullable column older replicas never read.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0050_alert_channel_site_url"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("ALTER TABLE public.alert_channel ADD COLUMN site_url text")
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("ALTER TABLE public.alert_channel DROP COLUMN site_url")
            .await?;
        Ok(())
    }
}

use sea_orm_migration::prelude::*;

/// `broadcast_source.not_streaming_since`: since when a source that sends the
/// stream itself has reported it is not sending, so Operations is told once a
/// stream stays off in a contest (`services::broadcast_watch`).
///
/// Additive: a nullable column older replicas never read.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0061_broadcast_source_streaming"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "ALTER TABLE public.broadcast_source ADD COLUMN not_streaming_since timestamp with time zone",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "ALTER TABLE public.broadcast_source DROP COLUMN not_streaming_since",
            )
            .await?;
        Ok(())
    }
}

use sea_orm_migration::prelude::*;

/// `broadcast_source.last_streamed_at`: when a source that sends the stream
/// itself last reported it was sending, so Operations is told once a
/// contest's stream stays off (`services::broadcast_watch`).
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
                "ALTER TABLE public.broadcast_source ADD COLUMN last_streamed_at timestamp with time zone",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("ALTER TABLE public.broadcast_source DROP COLUMN last_streamed_at")
            .await?;
        Ok(())
    }
}

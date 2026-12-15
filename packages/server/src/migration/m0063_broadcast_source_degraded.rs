use sea_orm_migration::prelude::*;

/// `broadcast_source.watched` and `broadcast_source.degraded_since`: a
/// source other than an overlay can ask Operations to watch it, and any
/// source can report that it runs but does part of its work only, so
/// Operations is told once that lasts (`services::broadcast_watch`).
///
/// Additive: a defaulted and a nullable column older replicas never read.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0063_broadcast_source_degraded"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "ALTER TABLE public.broadcast_source \
                 ADD COLUMN watched boolean NOT NULL DEFAULT false, \
                 ADD COLUMN degraded_since timestamp with time zone",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "ALTER TABLE public.broadcast_source DROP COLUMN watched, DROP COLUMN degraded_since",
            )
            .await?;
        Ok(())
    }
}

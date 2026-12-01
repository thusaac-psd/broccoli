use sea_orm_migration::prelude::*;

/// Drops `task_cache`: workers keep their step cache in Redis, which each of
/// them reaches already, so a worker needs no database connection for it.
/// The entries it held are a cache; a step whose entry is gone runs again.
///
/// Not additive (release/docs/upgrade.md): a worker of the previous release
/// reads and writes this table.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0026_task_cache_removed"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("DROP TABLE public.task_cache")
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "CREATE TABLE public.task_cache (cache_key character varying NOT NULL, \
                 outputs jsonb NOT NULL, created_at timestamp with time zone NOT NULL, \
                 CONSTRAINT task_cache_pkey PRIMARY KEY (cache_key))",
            )
            .await?;
        Ok(())
    }
}

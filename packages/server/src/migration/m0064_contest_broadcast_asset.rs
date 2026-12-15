use sea_orm_migration::prelude::*;

/// `contest_broadcast_asset`: the broadcast's own artwork for a contest
/// (backgrounds, the event logo, sponsor logos), stored by content hash and
/// served to the contest's staff and broadcast keys, never to the public.
/// It goes with its contest: deleting the contest row deletes them.
///
/// Additive: a new table older replicas never read.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0064_contest_broadcast_asset"
    }
}

const UP: &str = r#"
CREATE TABLE public.contest_broadcast_asset (
    contest_id integer NOT NULL,
    content_hash character varying NOT NULL,
    name text NOT NULL,
    content_type character varying NOT NULL,
    width integer NOT NULL,
    height integer NOT NULL,
    size bigint NOT NULL,
    created_at timestamp with time zone NOT NULL,
    CONSTRAINT contest_broadcast_asset_pkey PRIMARY KEY (contest_id, content_hash),
    CONSTRAINT contest_broadcast_asset_contest_fkey FOREIGN KEY (contest_id)
        REFERENCES public.contest (id) ON DELETE CASCADE
);
"#;

const DOWN: &str = r#"
DROP TABLE public.contest_broadcast_asset;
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

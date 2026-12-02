use sea_orm_migration::prelude::*;

/// Contest archives: each export of one or more contests to a `.zip` an admin
/// downloads, run as a background job by whichever server claims it
/// (`crate::archive::job`). A row is the job and, once done, the archive's
/// blob.
///
/// Additive (release/docs/upgrade.md): a new table only, so servers of the
/// previous release keep working beside it.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0029_contest_archive"
    }
}

const UP: &str = r#"
CREATE TABLE public.contest_archive (
    id serial PRIMARY KEY,
    contest_ids jsonb NOT NULL,
    requested_by integer REFERENCES public."user"(id) ON DELETE SET NULL,
    status text NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'running', 'done', 'failed')),
    progress_done bigint NOT NULL DEFAULT 0,
    progress_total bigint NOT NULL DEFAULT 0,
    owner_server_id text,
    heartbeat_at timestamp with time zone,
    attempts integer NOT NULL DEFAULT 0,
    file_name text,
    blob_hash text,
    size_bytes bigint,
    warnings jsonb NOT NULL DEFAULT '[]'::jsonb,
    error text,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    started_at timestamp with time zone,
    finished_at timestamp with time zone
);
CREATE INDEX idx_contest_archive_open ON public.contest_archive USING btree (id)
    WHERE status IN ('queued', 'running');
"#;

const DOWN: &str = r#"
DROP TABLE IF EXISTS public.contest_archive;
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

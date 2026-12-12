use sea_orm_migration::prelude::*;

/// Import jobs: every upload the platform imports (a problem package's
/// preview and import, a ZIP of test cases) runs as a background job on
/// whichever server takes it (`services::import_job`), from the archive
/// the request stored, and the browser follows its row. A row is the job,
/// its progress and, once it ends, its result or error.
///
/// Additive (release/docs/upgrade.md): a new table only, so servers of the
/// previous release keep working beside it.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0048_import_job"
    }
}

const UP: &str = r#"
CREATE TABLE public.import_job (
    id serial PRIMARY KEY,
    kind text NOT NULL,
    params jsonb NOT NULL,
    input_hash text NOT NULL,
    requested_by integer NOT NULL REFERENCES public."user"(id) ON DELETE CASCADE,
    status text NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'running', 'done', 'failed')),
    progress_done bigint NOT NULL DEFAULT 0,
    progress_total bigint NOT NULL DEFAULT 0,
    owner_server_id text,
    heartbeat_at timestamp with time zone,
    result jsonb,
    error jsonb,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    started_at timestamp with time zone,
    finished_at timestamp with time zone
);
CREATE INDEX idx_import_job_open ON public.import_job USING btree (id)
    WHERE status IN ('queued', 'running');
CREATE INDEX idx_import_job_finished ON public.import_job USING btree (finished_at)
    WHERE finished_at IS NOT NULL;
CREATE INDEX idx_import_job_input ON public.import_job USING btree (input_hash);
"#;

const DOWN: &str = r#"
DROP TABLE IF EXISTS public.import_job;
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

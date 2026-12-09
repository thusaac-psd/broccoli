use sea_orm_migration::prelude::*;

/// The claim takes live submissions first, then replacements of a
/// submission's result, then deferred rejudges, each in arrival order; a
/// rejudge progresses through its own share of each claim pass, which scans
/// only the rows that do not stand for their submission (`NOT is_current`).
/// The claim index (`idx_submission_judgement_claim`) is rebuilt on that
/// order, so both scans read it from its start.
///
/// Additive (release/docs/upgrade.md): servers of the previous release keep
/// working against it (their claim takes the same rows, ordered without the
/// index), so a release that adds only migrations like it rolls server by
/// server.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0044_claim_live_first"
    }
}

const UP: &str = r#"
DROP INDEX public.idx_submission_judgement_claim;
CREATE INDEX idx_submission_judgement_claim ON public.submission_judgement
    USING btree (is_current DESC, apply_when_final DESC, created_at)
    WHERE ((status)::text = 'Queued'::text);
"#;

const DOWN: &str = r#"
DROP INDEX public.idx_submission_judgement_claim;
CREATE INDEX idx_submission_judgement_claim ON public.submission_judgement
    USING btree (((is_current OR apply_when_final)) DESC, created_at)
    WHERE ((status)::text = 'Queued'::text);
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

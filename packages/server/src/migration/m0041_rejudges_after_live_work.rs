use sea_orm_migration::prelude::*;

/// A rejudge an administrator starts (`submission_judgement.triggered_by_user_id`
/// set) is claimed after the live submissions that arrived with it, not
/// beside them in arrival order: a bulk rejudge mid-contest would otherwise
/// put every new submission behind the whole rejudge. Within each tier
/// (current results and their replacements, then deferred rejudges) the
/// platform's own judgements (a submission's first judging, a system error's
/// retry) go first, then rejudges, each in arrival order. The claim index
/// (`idx_submission_judgement_claim`) is rebuilt on that order.
///
/// Additive: servers of the previous release keep working against it (their
/// claim takes the same rows, ordered without the index).
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0041_rejudges_after_live_work"
    }
}

const UP: &str = r#"
DROP INDEX public.idx_submission_judgement_claim;
CREATE INDEX idx_submission_judgement_claim ON public.submission_judgement
    USING btree (((is_current OR apply_when_final)) DESC, ((triggered_by_user_id IS NULL)) DESC, created_at)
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

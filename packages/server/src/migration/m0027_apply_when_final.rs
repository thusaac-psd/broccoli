use sea_orm_migration::prelude::*;

/// Whether a judgement replaces its submission's current one once it is
/// final (`entity::submission_judgement::Model::apply_when_final`): a rejudge
/// of a submission that shows a result runs beside the judgement that result
/// is from, so every board and plugin keeps reading it until the new verdict
/// is in, and the swap is one transaction (`judging::apply_when_final`).
///
/// Plugins read the table, so the plugin group role (named in
/// `plugin_group_role`, see m0001) may read the new column as it reads every
/// other column that is not content. The partial index keeps the scan for
/// final judgements still to apply to the rows it finds.
///
/// The claim takes a replacement in arrival order beside live submissions,
/// before deferred rejudges, so the claim index
/// (`idx_submission_judgement_claim`) is rebuilt on that order.
///
/// Additive (release/docs/upgrade.md): servers of the previous release keep
/// working against it (their claim takes the same rows, ordered without the
/// index), so a release that adds only migrations like it rolls server by
/// server.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0027_apply_when_final"
    }
}

const UP: &str = r#"
ALTER TABLE public.submission_judgement ADD COLUMN apply_when_final boolean NOT NULL DEFAULT false;
CREATE INDEX idx_submission_judgement_apply_when_final
    ON public.submission_judgement (finalized_at) WHERE apply_when_final;
DROP INDEX public.idx_submission_judgement_claim;
CREATE INDEX idx_submission_judgement_claim ON public.submission_judgement
    USING btree (((is_current OR apply_when_final)) DESC, created_at)
    WHERE ((status)::text = 'Queued'::text);
DO $$
DECLARE
  plugin_group name;
BEGIN
  SELECT g.name INTO plugin_group FROM public.plugin_group_role g LIMIT 1;
  IF plugin_group IS NULL THEN
    RETURN;
  END IF;
  EXECUTE format('GRANT SELECT (apply_when_final) ON public.submission_judgement TO %I', plugin_group);
EXCEPTION
  WHEN insufficient_privilege THEN
    RAISE WARNING 'plugin group grants skipped (insufficient privilege): %', SQLERRM;
END $$;
"#;

const DOWN: &str = r#"
DROP INDEX public.idx_submission_judgement_claim;
CREATE INDEX idx_submission_judgement_claim ON public.submission_judgement
    USING btree (is_current DESC, created_at) WHERE ((status)::text = 'Queued'::text);
DROP INDEX IF EXISTS public.idx_submission_judgement_apply_when_final;
ALTER TABLE public.submission_judgement DROP COLUMN apply_when_final;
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

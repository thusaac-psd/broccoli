use sea_orm_migration::prelude::*;

/// Submissions indexed by contest, then problem: every contest-scoped read of
/// submissions (a contest's board, which every contestant polls, its
/// submission list, and a board's per-problem reads) finds that contest's
/// rows through the index instead of scanning every submission the
/// installation holds. `problem_id` second serves the boards' join to
/// `contest_problem` and their reads restricted to some problems.
///
/// Additive (release/docs/upgrade.md): an index only, so servers of the
/// previous release keep working against it and a release that adds only
/// migrations like it rolls server by server.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0028_submission_contest_index"
    }
}

const UP: &str = r#"
CREATE INDEX idx_submission_contest_problem ON public.submission
    USING btree (contest_id, problem_id);
"#;

const DOWN: &str = r#"
DROP INDEX IF EXISTS public.idx_submission_contest_problem;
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

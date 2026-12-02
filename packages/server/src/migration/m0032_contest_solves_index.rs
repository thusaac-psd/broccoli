use sea_orm_migration::prelude::*;

/// An index of a contest's accepted submissions, by contestant and problem,
/// in submission order: what reads a contest's solves (which contestant
/// solved which problem first, and when) scans instead of every submission
/// of the contest. Only accepted submissions are in it, so it stays a small
/// part of the table and costs a write only when a verdict is `Accepted`.
///
/// Additive: an index older replicas never name.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0032_contest_solves_index"
    }
}

const UP: &str = "CREATE INDEX idx_submission_contest_solves ON public.submission \
    USING btree (contest_id, user_id, problem_id, created_at) \
    WHERE verdict = 'Accepted'";

const DOWN: &str = "DROP INDEX public.idx_submission_contest_solves";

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

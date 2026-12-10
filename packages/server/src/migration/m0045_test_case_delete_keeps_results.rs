use sea_orm_migration::prelude::*;

/// Deleting a test case keeps the results judged on it: the results'
/// `test_case_id` becomes NULL (`ON DELETE SET NULL`) instead of the delete
/// being refused, so a problem's test data can be replaced after submissions
/// were judged on it. Those results stay with their judgements as history;
/// the delete moves the problem's `inputs_version`, so the judgements read as
/// judged on earlier inputs until they are rejudged.
///
/// The delete finds the results to clear through
/// `idx_test_case_result_test_case`, so it reads only the deleted cases' rows
/// instead of scanning every result.
///
/// Additive (release/docs/upgrade.md): servers of the previous release keep
/// working against it (they refuse such deletes themselves), so a release
/// that adds only migrations like it rolls server by server.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0045_test_case_delete_keeps_results"
    }
}

const UP: &str = r#"
CREATE INDEX idx_test_case_result_test_case ON public.test_case_result
    USING btree (test_case_id) WHERE (test_case_id IS NOT NULL);
ALTER TABLE public.test_case_result DROP CONSTRAINT "fk-test_case_result-test_case_id";
ALTER TABLE public.test_case_result
    ADD CONSTRAINT "fk-test_case_result-test_case_id" FOREIGN KEY (test_case_id)
    REFERENCES public.test_case(id) ON DELETE SET NULL;
"#;

const DOWN: &str = r#"
ALTER TABLE public.test_case_result DROP CONSTRAINT "fk-test_case_result-test_case_id";
ALTER TABLE public.test_case_result
    ADD CONSTRAINT "fk-test_case_result-test_case_id" FOREIGN KEY (test_case_id)
    REFERENCES public.test_case(id);
DROP INDEX public.idx_test_case_result_test_case;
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

use sea_orm_migration::prelude::*;

/// Which judges answer the questions about each contest problem:
/// `contest_problem_judge`, one row per judge and problem. A judge with rows
/// in a contest is scoped to it: their desk lists the questions about their
/// problems and the general ones, and they answer only those. A judge with
/// none answers every question, as the head judges do.
///
/// Rows go with their contest problem and with their judge's account.
/// Staff arrangement, not contest data, so plugins cannot read it.
///
/// Additive: a new table older replicas never read.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0069_clarification_judges"
    }
}

const UP: &str = r#"
CREATE TABLE public.contest_problem_judge (
    contest_id integer NOT NULL,
    problem_id integer NOT NULL,
    user_id integer NOT NULL,
    CONSTRAINT contest_problem_judge_pkey PRIMARY KEY (contest_id, problem_id, user_id),
    CONSTRAINT "fk-contest_problem_judge-contest_problem" FOREIGN KEY (contest_id, problem_id)
        REFERENCES public.contest_problem(contest_id, problem_id) ON DELETE CASCADE,
    CONSTRAINT "fk-contest_problem_judge-user_id" FOREIGN KEY (user_id)
        REFERENCES public."user"(id) ON DELETE CASCADE
);
CREATE INDEX "idx-contest_problem_judge-contest_user"
    ON public.contest_problem_judge USING btree (contest_id, user_id);
"#;

const DOWN: &str = r#"
DROP TABLE public.contest_problem_judge;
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

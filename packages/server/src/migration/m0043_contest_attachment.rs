use sea_orm_migration::prelude::*;

/// `contest_attachment`: files attached to a contest as a whole (one PDF
/// with every statement, a rules sheet), shaped like `problem_attachment`
/// and read under the same gate as the contest's problems. It goes with its
/// contest: deleting the contest row deletes them, and a soft-deleted
/// contest hides them (`utils::soft_delete::find_active_child`).
///
/// Additive: a new table older replicas never read.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0043_contest_attachment"
    }
}

const UP: &str = r#"
CREATE TABLE public.contest_attachment (
    id uuid NOT NULL,
    contest_id integer NOT NULL,
    path text NOT NULL,
    content_hash character varying NOT NULL,
    filename character varying NOT NULL,
    content_type character varying,
    size bigint NOT NULL,
    created_at timestamp with time zone NOT NULL,
    CONSTRAINT contest_attachment_pkey PRIMARY KEY (id),
    CONSTRAINT contest_attachment_contest_fkey FOREIGN KEY (contest_id)
        REFERENCES public.contest (id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX "idx-contest_attachment-contest_path"
    ON public.contest_attachment USING btree (contest_id, path);
"#;

const DOWN: &str = r#"
DROP TABLE public.contest_attachment;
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

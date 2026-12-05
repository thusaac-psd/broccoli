use sea_orm_migration::prelude::*;

/// `client_issue_screenshot`: the picture of the page a user attached to a
/// technical problem they reported (`services::client_issues`), one per
/// report at most, apart from `client_issue` so listing issues never reads
/// the bytes. It goes with its issue: pruning or deleting the issue deletes
/// it.
///
/// Additive: a new table older replicas never read.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0041_client_issue_screenshot"
    }
}

const UP: &str = r#"
CREATE TABLE public.client_issue_screenshot (
    issue_id bigint NOT NULL,
    content_type character varying NOT NULL,
    data bytea NOT NULL,
    CONSTRAINT client_issue_screenshot_pkey PRIMARY KEY (issue_id),
    CONSTRAINT client_issue_screenshot_issue_fkey FOREIGN KEY (issue_id)
        REFERENCES public.client_issue (id) ON DELETE CASCADE
);
"#;

const DOWN: &str = r#"
DROP TABLE public.client_issue_screenshot;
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

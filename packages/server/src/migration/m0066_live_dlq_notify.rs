use sea_orm_migration::prelude::*;

/// Announce on the live channel (`services::live_events::DB_CHANNEL`) that
/// the dead letter queue changed, as the writing transaction commits: every
/// path that writes `dead_letter_message` (judging, hooks, the queue's own
/// consumer, operators) is heard, without each carrying the live events.
/// A row trigger, so a statement that changes no row says nothing; Postgres
/// sends one notification per transaction however many rows it changed.
///
/// Additive: older replicas do not listen, and the notification costs them
/// nothing.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0066_live_dlq_notify"
    }
}

const UP: &str = r#"
CREATE FUNCTION public.broccoli_live_dlq_changed() RETURNS trigger
    LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('broccoli_live', 'dlq');
    RETURN NULL;
END $$;

CREATE TRIGGER broccoli_live_dlq_changed
    AFTER INSERT OR UPDATE OR DELETE ON public.dead_letter_message
    FOR EACH ROW EXECUTE FUNCTION public.broccoli_live_dlq_changed();
"#;

const DOWN: &str = r#"
DROP TRIGGER broccoli_live_dlq_changed ON public.dead_letter_message;
DROP FUNCTION public.broccoli_live_dlq_changed();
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

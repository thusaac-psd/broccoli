use sea_orm_migration::prelude::*;

/// Per-contestant start offsets: `contest_user.start_offset_seconds`, how
/// late a contestant starts. A contestant who starts late gets the contest's
/// full length from their own start (`broccoli_types::ContestClock::with_offset`),
/// so their submit window, their elapsed times and their penalty all count
/// from it.
///
/// The contest keeps running until its last contestant is done, so the
/// contest row carries `contest.max_start_offset_seconds`, the largest offset
/// of any contestant, and the contest's phase ends that much later. The
/// triggers `contest_user_start_offset_*` rewrite it from `contest_user` in
/// the transaction that changes an offset or removes a contestant who had
/// one, so reading a contest never costs a statement of its own. They fire
/// only when a non-zero offset is involved, so registering contestants costs
/// nothing more. The function locks the contest row before it reads the
/// offsets, so two changes at once agree on the largest.
///
/// Its own migration, apart from other `contest_user` columns, so it
/// renumbers on its own.
///
/// Additive: two defaulted columns older replicas never read.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0033_contest_start_offset"
    }
}

const UP: &str = r#"
ALTER TABLE public.contest_user ADD COLUMN start_offset_seconds integer DEFAULT 0 NOT NULL;
ALTER TABLE public.contest_user ADD CONSTRAINT contest_user_start_offset_not_negative
    CHECK (start_offset_seconds >= 0);
ALTER TABLE public.contest ADD COLUMN max_start_offset_seconds integer DEFAULT 0 NOT NULL;

CREATE FUNCTION public.contest_user_start_offset_max() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE
  target integer := CASE WHEN TG_OP = 'DELETE' THEN OLD.contest_id ELSE NEW.contest_id END;
BEGIN
  PERFORM 1 FROM public.contest WHERE id = target FOR UPDATE;
  UPDATE public.contest c SET max_start_offset_seconds = (
    SELECT COALESCE(MAX(cu.start_offset_seconds), 0)
      FROM public.contest_user cu WHERE cu.contest_id = target)
   WHERE c.id = target;
  RETURN NULL;
END;
$$;
CREATE TRIGGER contest_user_start_offset_insert AFTER INSERT ON public.contest_user
    FOR EACH ROW WHEN (NEW.start_offset_seconds <> 0)
    EXECUTE FUNCTION public.contest_user_start_offset_max();
CREATE TRIGGER contest_user_start_offset_update AFTER UPDATE OF start_offset_seconds ON public.contest_user
    FOR EACH ROW WHEN (OLD.start_offset_seconds IS DISTINCT FROM NEW.start_offset_seconds)
    EXECUTE FUNCTION public.contest_user_start_offset_max();
CREATE TRIGGER contest_user_start_offset_delete AFTER DELETE ON public.contest_user
    FOR EACH ROW WHEN (OLD.start_offset_seconds <> 0)
    EXECUTE FUNCTION public.contest_user_start_offset_max();
"#;

const DOWN: &str = r#"
DROP TRIGGER contest_user_start_offset_delete ON public.contest_user;
DROP TRIGGER contest_user_start_offset_update ON public.contest_user;
DROP TRIGGER contest_user_start_offset_insert ON public.contest_user;
DROP FUNCTION public.contest_user_start_offset_max();
ALTER TABLE public.contest DROP COLUMN max_start_offset_seconds;
ALTER TABLE public.contest_user DROP COLUMN start_offset_seconds;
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

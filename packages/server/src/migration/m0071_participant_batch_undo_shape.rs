use sea_orm_migration::prelude::*;

/// The undo of a seat change names where the change put each participant as
/// well as where they sat, so a team moved again since stays where it is. A
/// batch recorded with only where they sat cannot tell the two apart and is
/// no longer undone: its `undo` is cleared.
///
/// Additive (release/docs/upgrade.md): the schema stays as it is, and a
/// server of the previous release answers a batch with no `undo` as one it
/// cannot undo.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0071_participant_batch_undo_shape"
    }
}

const UP: &str = r#"
UPDATE public.participant_batch SET undo = NULL
WHERE undo->>'op' = 'reseat'
  AND EXISTS (
      SELECT 1 FROM jsonb_array_elements(undo->'rows') AS r(entry)
      WHERE NOT (r.entry ? 'before' AND r.entry ? 'after')
  );
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    /// The cleared changes are gone; the schema is the same either way.
    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}

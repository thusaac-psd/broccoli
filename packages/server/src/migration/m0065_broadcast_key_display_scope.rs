use sea_orm_migration::prelude::*;

/// A fourth scope of broadcast key, `display`: a screen in public view,
/// such as a projector in the hall or a team's own machine.
///
/// Additive: the constraint only widens, so every key stored before it
/// still passes.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0065_broadcast_key_display_scope"
    }
}

const UP: &str = r#"
ALTER TABLE public.broadcast_key DROP CONSTRAINT "chk-broadcast_key-scope";
ALTER TABLE public.broadcast_key ADD CONSTRAINT "chk-broadcast_key-scope"
    CHECK (scope IN ('overlay', 'desk', 'relay', 'display'));
"#;

const DOWN: &str = r#"
ALTER TABLE public.broadcast_key DROP CONSTRAINT "chk-broadcast_key-scope";
ALTER TABLE public.broadcast_key ADD CONSTRAINT "chk-broadcast_key-scope"
    CHECK (scope IN ('overlay', 'desk', 'relay'));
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

use sea_orm_migration::prelude::*;

/// A third scope of broadcast key, `relay`: the machine that serves the
/// broadcast's media to its sources holds it.
///
/// Additive: the constraint only widens, so every key stored before it
/// still passes.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0062_broadcast_key_relay_scope"
    }
}

const UP: &str = r#"
ALTER TABLE public.broadcast_key DROP CONSTRAINT "chk-broadcast_key-scope";
ALTER TABLE public.broadcast_key ADD CONSTRAINT "chk-broadcast_key-scope"
    CHECK (scope IN ('overlay', 'desk', 'relay'));
"#;

const DOWN: &str = r#"
ALTER TABLE public.broadcast_key DROP CONSTRAINT "chk-broadcast_key-scope";
ALTER TABLE public.broadcast_key ADD CONSTRAINT "chk-broadcast_key-scope"
    CHECK (scope IN ('overlay', 'desk'));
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

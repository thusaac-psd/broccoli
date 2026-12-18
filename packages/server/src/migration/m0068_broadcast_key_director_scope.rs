use sea_orm_migration::prelude::*;

/// A fifth scope of broadcast key, `director`: a program that proposes
/// what goes on air.
///
/// Additive: the constraint only widens, so every key stored before it
/// still passes.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0068_broadcast_key_director_scope"
    }
}

const UP: &str = r#"
ALTER TABLE public.broadcast_key DROP CONSTRAINT "chk-broadcast_key-scope";
ALTER TABLE public.broadcast_key ADD CONSTRAINT "chk-broadcast_key-scope"
    CHECK (scope IN ('overlay', 'desk', 'relay', 'display', 'director'));
"#;

const DOWN: &str = r#"
ALTER TABLE public.broadcast_key DROP CONSTRAINT "chk-broadcast_key-scope";
ALTER TABLE public.broadcast_key ADD CONSTRAINT "chk-broadcast_key-scope"
    CHECK (scope IN ('overlay', 'desk', 'relay', 'display'));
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

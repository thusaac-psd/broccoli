use sea_orm_migration::prelude::*;

/// Who a broadcast key is for (`scope`), chosen when it is made: `overlay`
/// for the on-air sources, whose address sits in every OBS source and scene
/// collection, and `desk` for the people presenting the broadcast. The host
/// reads the same contest for both; a plugin route is told the scope, so it
/// can keep the broadcast's own material (notes for the presenters) from a
/// key that is on every on-air machine.
///
/// Additive: a defaulted column, so the keys made before it, and those an
/// older replica makes, are overlay keys.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0058_broadcast_key_scope"
    }
}

const UP: &str = r#"
ALTER TABLE public.broadcast_key ADD COLUMN scope text NOT NULL DEFAULT 'overlay';
ALTER TABLE public.broadcast_key ADD CONSTRAINT "chk-broadcast_key-scope"
    CHECK (scope IN ('overlay', 'desk'));
"#;

const DOWN: &str = r#"
ALTER TABLE public.broadcast_key DROP CONSTRAINT "chk-broadcast_key-scope";
ALTER TABLE public.broadcast_key DROP COLUMN scope;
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

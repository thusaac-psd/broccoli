use sea_orm_migration::prelude::*;

/// Postgres's JIT stays off for every session of the database, the server's,
/// its plugins' roles' and any behind a pooler alike. JIT compiles a plan
/// whose estimated cost crosses `jit_above_cost`, and the planner prices the
/// fleet predicates of the claim and the runnable scans (`providers::runnable`)
/// over small, rarely analyzed tables far above what they cost to run: every
/// claim would spend seconds compiling a plan that runs in milliseconds. The
/// setting belongs to the database, which the app role owns, so no operator
/// sets it; a session also asks for it when it sends startup options
/// (`common::db::PgSession`).
///
/// Additive (release/docs/upgrade.md): servers of the previous release run
/// the same statements without JIT.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0026_jit_off"
    }
}

const UP: &str = r#"
DO $$ BEGIN
  EXECUTE format('ALTER DATABASE %I SET jit = off', current_database());
END $$;
"#;

const DOWN: &str = r#"
DO $$ BEGIN
  EXECUTE format('ALTER DATABASE %I RESET jit', current_database());
END $$;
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

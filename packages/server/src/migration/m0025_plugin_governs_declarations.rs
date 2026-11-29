use sea_orm_migration::prelude::*;

/// `plugin.governs` also records two declarations of a plugin's manifest, as
/// `plugin_lifecycle::Governs` reads them: `config_namespaces` (each config
/// namespace with the scopes it is configured at), so a replica that does not
/// serve the plugin still lists every namespace it declares at a target,
/// withheld; and `outside_contest` (the kinds of resource its visibility query
/// decides when read outside any contest), so while it cannot answer only
/// those reads stay withheld. The shape check holds exactly these keys too.
///
/// A row recorded earlier gains both as empty arrays: until the plugin's
/// manifest is recorded again (at the next start of a replica with its
/// bundled copy, or its next publish), it lists no namespace it has no row
/// for and withholds no read outside its contests.
///
/// Not additive (release/docs/upgrade.md): the rows servers of the previous
/// release write lack the new keys, so they stop before it runs.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0025_plugin_governs_declarations"
    }
}

const KEYS: &str = "ARRAY['visibility', 'contest_types', 'problem_types', 'checker_formats', \
                    'languages', 'unchecked_problem_types', 'hooks', 'judging_inputs', \
                    'checker_languages', 'config_namespaces', 'outside_contest']";

fn up() -> String {
    format!(
        r#"
ALTER TABLE public.plugin DROP CONSTRAINT plugin_governs_shape;
UPDATE public.plugin
   SET governs = governs || '{{"config_namespaces": [], "outside_contest": []}}'::jsonb
 WHERE governs IS NOT NULL;
ALTER TABLE public.plugin ADD CONSTRAINT plugin_governs_shape CHECK (
    governs IS NULL OR (
        jsonb_typeof(governs) = 'object'
        AND governs ?& {KEYS}
        AND governs - {KEYS} = '{{}}'::jsonb
        AND jsonb_typeof(governs -> 'visibility') = 'boolean'
        AND jsonb_typeof(governs -> 'contest_types') = 'array'
        AND jsonb_typeof(governs -> 'problem_types') = 'array'
        AND jsonb_typeof(governs -> 'checker_formats') = 'array'
        AND jsonb_typeof(governs -> 'languages') = 'array'
        AND jsonb_typeof(governs -> 'unchecked_problem_types') = 'array'
        AND jsonb_typeof(governs -> 'hooks') = 'array'
        AND jsonb_typeof(governs -> 'judging_inputs') = 'array'
        AND jsonb_typeof(governs -> 'checker_languages') = 'array'
        AND jsonb_typeof(governs -> 'config_namespaces') = 'array'
        AND jsonb_typeof(governs -> 'outside_contest') = 'array'
    )
);
"#
    )
}

const DOWN: &str = r#"
ALTER TABLE public.plugin DROP CONSTRAINT plugin_governs_shape;
UPDATE public.plugin SET governs = governs - 'config_namespaces' - 'outside_contest'
 WHERE governs IS NOT NULL;
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(&up()).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(DOWN).await?;
        Ok(())
    }
}

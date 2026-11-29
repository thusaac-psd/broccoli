use sea_orm_migration::prelude::*;

/// `plugin.governs` also records three declarations of a plugin's manifest,
/// as `plugin_lifecycle::Governs` reads them: `config_namespaces` (each config
/// namespace with the scopes it is configured at), so a replica that does not
/// serve the plugin still lists every namespace it declares at a target,
/// withheld; `outside_contest` (the kinds of resource its visibility query
/// decides when read outside any contest), so while it cannot answer only
/// those reads stay withheld; and `practice_contest_types` (the contest types
/// it declares judge practice, `[server] practice_contest_types`), so a type
/// judges a problem outside any contest only when its fleet-wide provider
/// lists it. The shape check holds exactly these keys too.
///
/// A row recorded earlier gains `config_namespaces` and
/// `practice_contest_types` as empty arrays, and `outside_contest` as every
/// kind for a plugin that decides visibility and as an empty array for one
/// that does not. Until the plugin's manifest is recorded again (at the next
/// start of a replica with its bundled copy, or its next publish), it lists no
/// namespace it has no row for and judges no practice, and a visibility plugin
/// that cannot answer withholds every read outside its contests: a plugin that
/// never loads again fails closed, and the next record narrows it to what the
/// plugin declares.
///
/// Not additive (release/docs/upgrade.md): the rows servers of the previous
/// release write lack the new keys, so they stop before it runs.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0025_plugin_governs_declarations"
    }
}

/// The keys the shape check holds before this migration.
const PREVIOUS_KEYS: &str = "ARRAY['visibility', 'contest_types', 'problem_types', \
                             'checker_formats', 'languages', 'unchecked_problem_types', \
                             'hooks', 'judging_inputs', 'checker_languages']";

const KEYS: &str = "ARRAY['visibility', 'contest_types', 'problem_types', 'checker_formats', \
                    'languages', 'unchecked_problem_types', 'hooks', 'judging_inputs', \
                    'checker_languages', 'config_namespaces', 'outside_contest', \
                    'practice_contest_types']";

/// The keys that hold an array; `visibility` holds a boolean.
const ARRAY_KEYS: [&str; 11] = [
    "contest_types",
    "problem_types",
    "checker_formats",
    "languages",
    "unchecked_problem_types",
    "hooks",
    "judging_inputs",
    "checker_languages",
    "config_namespaces",
    "outside_contest",
    "practice_contest_types",
];

fn up() -> String {
    let arrays: String = ARRAY_KEYS
        .iter()
        .map(|key| format!("\n        AND jsonb_typeof(governs -> '{key}') = 'array'"))
        .collect();
    format!(
        r#"
ALTER TABLE public.plugin DROP CONSTRAINT plugin_governs_shape;
UPDATE public.plugin
   SET governs = governs
       || '{{"config_namespaces": [], "practice_contest_types": []}}'::jsonb
       || jsonb_build_object('outside_contest', CASE WHEN (governs -> 'visibility')::boolean
              THEN '["problem", "sample", "attachment", "submission"]'::jsonb
              ELSE '[]'::jsonb END)
 WHERE governs IS NOT NULL;
ALTER TABLE public.plugin ADD CONSTRAINT plugin_governs_shape CHECK (
    governs IS NULL OR (
        jsonb_typeof(governs) = 'object'
        AND governs ?& {KEYS}
        AND governs - {KEYS} = '{{}}'::jsonb
        AND jsonb_typeof(governs -> 'visibility') = 'boolean'{arrays}
    )
);
"#
    )
}

fn down() -> String {
    let arrays: String = ARRAY_KEYS[..8]
        .iter()
        .map(|key| format!("\n        AND jsonb_typeof(governs -> '{key}') = 'array'"))
        .collect();
    format!(
        r#"
ALTER TABLE public.plugin DROP CONSTRAINT plugin_governs_shape;
UPDATE public.plugin
   SET governs = governs - 'config_namespaces' - 'outside_contest' - 'practice_contest_types'
 WHERE governs IS NOT NULL;
ALTER TABLE public.plugin ADD CONSTRAINT plugin_governs_shape CHECK (
    governs IS NULL OR (
        jsonb_typeof(governs) = 'object'
        AND governs ?& {PREVIOUS_KEYS}
        AND governs - {PREVIOUS_KEYS} = '{{}}'::jsonb
        AND jsonb_typeof(governs -> 'visibility') = 'boolean'{arrays}
    )
);
"#
    )
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(&up()).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(&down()).await?;
        Ok(())
    }
}

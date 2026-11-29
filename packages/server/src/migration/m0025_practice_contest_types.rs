use sea_orm_migration::prelude::*;

/// What `plugin.governs` holds gains `practice_contest_types` (an array): the
/// contest types a plugin's manifest declares judge practice
/// (`[server] practice_contest_types`). The shape stays exact, one key set the
/// SQL and `plugin_lifecycle::Governs` read alike, so the check is replaced
/// by one that requires the new key too.
///
/// A row recorded before it gains the key as an empty array, read as "judges
/// no practice"; the replica that loads the plugin records its declaration
/// again at registration (`record_declared`).
///
/// Not additive (release/docs/upgrade.md): it is a constraint the rows
/// servers of the previous release write do not meet, so they stop before it
/// runs.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0025_practice_contest_types"
    }
}

const UP: &str = r#"
ALTER TABLE public.plugin DROP CONSTRAINT plugin_governs_shape;
UPDATE public.plugin
   SET governs = governs || '{"practice_contest_types": []}'::jsonb
 WHERE governs IS NOT NULL AND NOT governs ? 'practice_contest_types';
ALTER TABLE public.plugin ADD CONSTRAINT plugin_governs_shape CHECK (
    governs IS NULL OR (
        jsonb_typeof(governs) = 'object'
        AND governs ?& ARRAY['visibility', 'contest_types', 'problem_types', 'checker_formats',
                             'languages', 'unchecked_problem_types', 'hooks',
                             'judging_inputs', 'checker_languages', 'practice_contest_types']
        AND governs - ARRAY['visibility', 'contest_types', 'problem_types', 'checker_formats',
                            'languages', 'unchecked_problem_types', 'hooks',
                            'judging_inputs', 'checker_languages',
                            'practice_contest_types'] = '{}'::jsonb
        AND jsonb_typeof(governs -> 'visibility') = 'boolean'
        AND jsonb_typeof(governs -> 'contest_types') = 'array'
        AND jsonb_typeof(governs -> 'problem_types') = 'array'
        AND jsonb_typeof(governs -> 'checker_formats') = 'array'
        AND jsonb_typeof(governs -> 'languages') = 'array'
        AND jsonb_typeof(governs -> 'unchecked_problem_types') = 'array'
        AND jsonb_typeof(governs -> 'hooks') = 'array'
        AND jsonb_typeof(governs -> 'judging_inputs') = 'array'
        AND jsonb_typeof(governs -> 'checker_languages') = 'array'
        AND jsonb_typeof(governs -> 'practice_contest_types') = 'array'
    )
);
"#;

const DOWN: &str = r#"
ALTER TABLE public.plugin DROP CONSTRAINT plugin_governs_shape;
UPDATE public.plugin SET governs = governs - 'practice_contest_types' WHERE governs IS NOT NULL;
ALTER TABLE public.plugin ADD CONSTRAINT plugin_governs_shape CHECK (
    governs IS NULL OR (
        jsonb_typeof(governs) = 'object'
        AND governs ?& ARRAY['visibility', 'contest_types', 'problem_types', 'checker_formats',
                             'languages', 'unchecked_problem_types', 'hooks',
                             'judging_inputs', 'checker_languages']
        AND governs - ARRAY['visibility', 'contest_types', 'problem_types', 'checker_formats',
                            'languages', 'unchecked_problem_types', 'hooks',
                            'judging_inputs', 'checker_languages'] = '{}'::jsonb
    )
);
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

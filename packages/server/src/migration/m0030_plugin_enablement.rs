use sea_orm_migration::prelude::*;

/// Whether a plugin runs at a scope becomes a record of its own,
/// `plugin_enablement`: one per plugin and scope (a problem, a contest, a
/// problem in a contest, or plugin-wide), kept whether or not the plugin
/// stores a config there. It was a column of every config row
/// (`plugin_config.enabled`), so one plugin's namespaces at one scope could
/// disagree and a plugin could not be switched on where it stored no config.
///
/// The records keep where each plugin ran ([`records_from_switches`]). The
/// column goes.
///
/// A change to a record moves the config change counter, as a config change
/// does (`services::plugin_config_cache::expected`), and counts in the
/// judging inputs version of the problems it reaches when its plugin
/// declares judging inputs (`services::judging::inputs::expected`).
///
/// Not additive (release/docs/upgrade.md): it drops a column of plugin
/// configs that the previous release reads and writes.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0030_plugin_enablement"
    }
}

const CREATE: &str = r#"
CREATE TABLE public.plugin_enablement (
    scope character varying NOT NULL,
    ref_id character varying NOT NULL,
    plugin_id character varying NOT NULL,
    enabled boolean NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT "pk-plugin_enablement" PRIMARY KEY (scope, ref_id, plugin_id)
);
"#;

const DROP_COLUMN: &str = r#"
ALTER TABLE public.plugin_config DROP COLUMN enabled;
CREATE CONSTRAINT TRIGGER broccoli_plugin_enablement_changed
  AFTER INSERT OR UPDATE OR DELETE ON public.plugin_enablement
  DEFERRABLE INITIALLY DEFERRED
  FOR EACH ROW EXECUTE FUNCTION public.broccoli_plugin_config_changed();
CREATE TRIGGER broccoli_plugin_enablement_changed_truncate
  AFTER TRUNCATE ON public.plugin_enablement
  FOR EACH STATEMENT EXECUTE FUNCTION public.broccoli_plugin_config_changed();
CREATE OR REPLACE FUNCTION public.broccoli_inputs_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
  changed jsonb;
  config_plugin text;
  config_namespace text;
BEGIN
  IF current_setting('broccoli.restoring', true) = 'on' THEN
    RETURN NULL;
  END IF;
  IF TG_OP = 'UPDATE'
     AND to_jsonb(OLD) - 'updated_at' - 'secret_refs'
         = to_jsonb(NEW) - 'updated_at' - 'secret_refs' THEN
    RETURN NULL;
  END IF;
  FOR changed IN
    SELECT r FROM unnest(ARRAY[
      CASE WHEN TG_OP <> 'INSERT' THEN to_jsonb(OLD) END,
      CASE WHEN TG_OP <> 'DELETE' THEN to_jsonb(NEW) END]) AS r
    WHERE r IS NOT NULL
  LOOP
    IF TG_TABLE_NAME NOT IN ('plugin_config', 'plugin_enablement') THEN
      UPDATE public.problem SET inputs_version = inputs_version + 1
       WHERE id = (changed->>'problem_id')::integer;
      CONTINUE;
    END IF;
    IF TG_TABLE_NAME = 'plugin_enablement' THEN
      config_plugin := changed->>'plugin_id';
      CONTINUE WHEN NOT EXISTS (
        SELECT 1 FROM public.plugin p
         WHERE p.id = config_plugin
           AND jsonb_array_length(p.governs -> 'judging_inputs') > 0);
    ELSE
      IF changed->>'scope' = 'plugin' THEN
        config_plugin := changed->>'ref_id';
        config_namespace := changed->>'namespace';
      ELSE
        config_plugin := split_part(changed->>'namespace', ':', 1);
        config_namespace := substring(changed->>'namespace' FROM '^[^:]*:(.*)$');
      END IF;
      CONTINUE WHEN NOT EXISTS (
        SELECT 1 FROM public.plugin p
         WHERE p.id = config_plugin AND p.governs -> 'judging_inputs' ? config_namespace);
    END IF;
    CASE changed->>'scope'
      WHEN 'problem' THEN
        UPDATE public.problem SET inputs_version = inputs_version + 1
         WHERE id = substring(changed->>'ref_id' FROM '^([0-9]+)$')::integer;
      WHEN 'contest_problem' THEN
        UPDATE public.problem SET inputs_version = inputs_version + 1
         WHERE id = substring(changed->>'ref_id' FROM '^[0-9]+:([0-9]+)$')::integer;
      WHEN 'contest' THEN
        UPDATE public.problem SET inputs_version = inputs_version + 1
         WHERE id IN (SELECT p.id FROM public.problem p
                        JOIN public.contest_problem cp ON cp.problem_id = p.id
                       WHERE cp.contest_id
                             = substring(changed->>'ref_id' FROM '^([0-9]+)$')::integer
                       ORDER BY p.id FOR UPDATE OF p);
      WHEN 'plugin' THEN
        UPDATE public.plugin SET inputs_epoch = inputs_epoch + 1 WHERE id = config_plugin;
      ELSE
        NULL;
    END CASE;
  END LOOP;
  RETURN NULL;
END $$;
CREATE TRIGGER broccoli_inputs_changed AFTER INSERT OR UPDATE OR DELETE ON public.plugin_enablement
  FOR EACH ROW EXECUTE FUNCTION public.broccoli_inputs_changed();
"#;

const DOWN: &str = r#"
ALTER TABLE public.plugin_config ADD COLUMN enabled boolean;
UPDATE public.plugin_config c SET enabled = e.enabled
  FROM public.plugin_enablement e
 WHERE e.scope = c.scope AND e.ref_id = c.ref_id
   AND e.plugin_id = CASE WHEN c.scope = 'plugin' THEN c.ref_id
                          ELSE split_part(c.namespace, ':', 1) END;
DROP TABLE public.plugin_enablement;
CREATE OR REPLACE FUNCTION public.broccoli_inputs_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
  changed jsonb;
  config_plugin text;
  config_namespace text;
BEGIN
  IF current_setting('broccoli.restoring', true) = 'on' THEN
    RETURN NULL;
  END IF;
  IF TG_OP = 'UPDATE'
     AND to_jsonb(OLD) - 'updated_at' - 'secret_refs'
         = to_jsonb(NEW) - 'updated_at' - 'secret_refs' THEN
    RETURN NULL;
  END IF;
  FOR changed IN
    SELECT r FROM unnest(ARRAY[
      CASE WHEN TG_OP <> 'INSERT' THEN to_jsonb(OLD) END,
      CASE WHEN TG_OP <> 'DELETE' THEN to_jsonb(NEW) END]) AS r
    WHERE r IS NOT NULL
  LOOP
    IF TG_TABLE_NAME <> 'plugin_config' THEN
      UPDATE public.problem SET inputs_version = inputs_version + 1
       WHERE id = (changed->>'problem_id')::integer;
      CONTINUE;
    END IF;
    IF changed->>'scope' = 'plugin' THEN
      config_plugin := changed->>'ref_id';
      config_namespace := changed->>'namespace';
    ELSE
      config_plugin := split_part(changed->>'namespace', ':', 1);
      config_namespace := substring(changed->>'namespace' FROM '^[^:]*:(.*)$');
    END IF;
    CONTINUE WHEN NOT EXISTS (
      SELECT 1 FROM public.plugin p
       WHERE p.id = config_plugin AND p.governs -> 'judging_inputs' ? config_namespace);
    CASE changed->>'scope'
      WHEN 'problem' THEN
        UPDATE public.problem SET inputs_version = inputs_version + 1
         WHERE id = substring(changed->>'ref_id' FROM '^([0-9]+)$')::integer;
      WHEN 'contest_problem' THEN
        UPDATE public.problem SET inputs_version = inputs_version + 1
         WHERE id = substring(changed->>'ref_id' FROM '^[0-9]+:([0-9]+)$')::integer;
      WHEN 'contest' THEN
        UPDATE public.problem SET inputs_version = inputs_version + 1
         WHERE id IN (SELECT p.id FROM public.problem p
                        JOIN public.contest_problem cp ON cp.problem_id = p.id
                       WHERE cp.contest_id
                             = substring(changed->>'ref_id' FROM '^([0-9]+)$')::integer
                       ORDER BY p.id FOR UPDATE OF p);
      WHEN 'plugin' THEN
        UPDATE public.plugin SET inputs_epoch = inputs_epoch + 1 WHERE id = config_plugin;
      ELSE
        NULL;
    END CASE;
  END LOOP;
  RETURN NULL;
END $$;
"#;

/// The statements that turn the per-config switches in `source` (rows of
/// `plugin_config` with their `enabled` column) into `plugin_enablement`
/// records, so each plugin runs exactly where it ran before.
///
/// It ran for a resource when any of its namespaces was on there, each
/// namespace by its own most specific row that said (contest problem,
/// contest, problem, then plugin-wide). So:
///
/// - each scope where some config of the plugin said gets a record, holding
///   whether the plugin ran at that scope by that rule, so what an admin set
///   there stays set there;
/// - each problem in a contest where none said gets a record only where the
///   records above it would now decide otherwise (one namespace switched on
///   for the contest and another off for the problem, say). Elsewhere the
///   records above already decide as the old rule did.
///
/// Existing records at a scope are replaced, as a restore replaces what it
/// restores.
pub(crate) fn records_from_switches(source: &str) -> Vec<String> {
    vec![
        "DROP TABLE IF EXISTS moved_switch_rows, moved_switch_runs".into(),
        format!(
            "CREATE TEMP TABLE moved_switch_rows AS \
             SELECT scope, ref_id, \
                    CASE WHEN scope = 'plugin' THEN ref_id \
                         ELSE split_part(namespace, ':', 1) END AS plugin_id, \
                    CASE WHEN scope = 'plugin' THEN namespace \
                         ELSE coalesce(substring(namespace FROM '^[^:]*:(.*)$'), namespace) END AS ns, \
                    enabled \
               FROM {source} WHERE enabled IS NOT NULL"
        ),
        // Read once for each problem in a contest and each plugin below.
        "CREATE INDEX ON moved_switch_rows (plugin_id)".into(),
        // Whether each plugin ran at each scope some config of it said at,
        // and at every problem in a contest, by the old rule.
        "CREATE TEMP TABLE moved_switch_runs AS \
         WITH instances AS ( \
             SELECT DISTINCT scope, ref_id, plugin_id FROM moved_switch_rows \
             UNION \
             SELECT 'contest_problem', cp.contest_id || ':' || cp.problem_id, r.plugin_id \
               FROM public.contest_problem cp \
              CROSS JOIN (SELECT DISTINCT plugin_id FROM moved_switch_rows) r) \
         SELECT i.scope, i.ref_id, i.plugin_id, bool_or(d.enabled) AS enabled \
           FROM instances i \
           JOIN LATERAL ( \
               SELECT DISTINCT ON (r.ns) r.ns, r.enabled \
                 FROM moved_switch_rows r \
                WHERE r.plugin_id = i.plugin_id \
                  AND ((r.scope = i.scope AND r.ref_id = i.ref_id) \
                       OR r.scope = 'plugin' \
                       OR (i.scope = 'contest_problem' AND r.scope = 'contest' \
                           AND r.ref_id = split_part(i.ref_id, ':', 1)) \
                       OR (i.scope = 'contest_problem' AND r.scope = 'problem' \
                           AND r.ref_id = split_part(i.ref_id, ':', 2))) \
                ORDER BY r.ns, CASE r.scope WHEN 'contest_problem' THEN 0 \
                                            WHEN 'contest' THEN 1 \
                                            WHEN 'problem' THEN 2 ELSE 3 END \
           ) d ON true \
          GROUP BY 1, 2, 3"
            .into(),
        "INSERT INTO public.plugin_enablement (scope, ref_id, plugin_id, enabled) \
         SELECT o.scope, o.ref_id, o.plugin_id, o.enabled FROM moved_switch_runs o \
          WHERE EXISTS (SELECT 1 FROM moved_switch_rows r \
                         WHERE (r.scope, r.ref_id, r.plugin_id) = (o.scope, o.ref_id, o.plugin_id)) \
         ON CONFLICT (scope, ref_id, plugin_id) DO UPDATE SET enabled = EXCLUDED.enabled"
            .into(),
        "INSERT INTO public.plugin_enablement (scope, ref_id, plugin_id, enabled) \
         SELECT o.scope, o.ref_id, o.plugin_id, o.enabled FROM moved_switch_runs o \
          WHERE o.scope = 'contest_problem' \
            AND NOT EXISTS (SELECT 1 FROM moved_switch_rows r \
                             WHERE (r.scope, r.ref_id, r.plugin_id) = (o.scope, o.ref_id, o.plugin_id)) \
            AND o.enabled IS DISTINCT FROM COALESCE( \
                (SELECT e.enabled FROM public.plugin_enablement e \
                  WHERE e.plugin_id = o.plugin_id AND e.scope = 'contest_problem' \
                    AND e.ref_id = o.ref_id), \
                (SELECT e.enabled FROM public.plugin_enablement e \
                  WHERE e.plugin_id = o.plugin_id AND e.scope = 'contest' \
                    AND e.ref_id = split_part(o.ref_id, ':', 1)), \
                (SELECT e.enabled FROM public.plugin_enablement e \
                  WHERE e.plugin_id = o.plugin_id AND e.scope = 'problem' \
                    AND e.ref_id = split_part(o.ref_id, ':', 2)), \
                (SELECT e.enabled FROM public.plugin_enablement e \
                  WHERE e.plugin_id = o.plugin_id AND e.scope = 'plugin'), \
                false) \
         ON CONFLICT (scope, ref_id, plugin_id) DO UPDATE SET enabled = EXCLUDED.enabled"
            .into(),
        "DROP TABLE moved_switch_rows, moved_switch_runs".into(),
    ]
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(CREATE).await?;
        for statement in records_from_switches("public.plugin_config") {
            db.execute_unprepared(&statement).await?;
        }
        db.execute_unprepared(DROP_COLUMN).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(DOWN).await?;
        Ok(())
    }
}

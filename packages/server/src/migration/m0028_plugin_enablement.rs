use sea_orm_migration::prelude::*;

/// Whether a plugin runs at a scope becomes a record of its own,
/// `plugin_enablement`: one per plugin and scope (a problem, a contest, a
/// problem in a contest, or plugin-wide), kept whether or not the plugin
/// stores a config there. It was a column of every config row
/// (`plugin_config.enabled`), so one plugin's namespaces at one scope could
/// disagree and a plugin could not be switched on where it stored no config.
///
/// Each scope's record is what its config rows said: on where any of the
/// plugin's namespaces was switched on there (the rule the host read them
/// by), off where they were only switched off, and no record where none
/// said. The column goes.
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
        "m0028_plugin_enablement"
    }
}

const UP: &str = r#"
CREATE TABLE public.plugin_enablement (
    scope character varying NOT NULL,
    ref_id character varying NOT NULL,
    plugin_id character varying NOT NULL,
    enabled boolean NOT NULL,
    updated_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT "pk-plugin_enablement" PRIMARY KEY (scope, ref_id, plugin_id)
);
INSERT INTO public.plugin_enablement (scope, ref_id, plugin_id, enabled)
SELECT scope, ref_id,
       CASE WHEN scope = 'plugin' THEN ref_id ELSE split_part(namespace, ':', 1) END,
       bool_or(enabled)
  FROM public.plugin_config
 WHERE enabled IS NOT NULL
 GROUP BY 1, 2, 3;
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

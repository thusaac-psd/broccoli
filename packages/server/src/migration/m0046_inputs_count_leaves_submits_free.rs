use sea_orm_migration::prelude::*;

/// The judging inputs triggers lock a contest's problems as their count's
/// own update does (`FOR NO KEY UPDATE`) instead of `FOR UPDATE`, so a
/// contest-wide change to a judging input, or to the contest's type, no
/// longer holds up a submission to one of its problems: the submission's
/// foreign key share-locks the problem row, which `FOR UPDATE` excluded
/// until the change committed. The locks are still taken by id, so two
/// changes on overlapping contests still never deadlock
/// (`services::judging::inputs::expected`).
///
/// Additive (release/docs/upgrade.md): servers of the previous release keep
/// working against it (the triggers count the same changes), so a release
/// that adds only migrations like it rolls server by server.
pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m0046_inputs_count_leaves_submits_free"
    }
}

const UP: &str = r#"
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
                       ORDER BY p.id FOR NO KEY UPDATE OF p);
      WHEN 'plugin' THEN
        UPDATE public.plugin SET inputs_epoch = inputs_epoch + 1 WHERE id = config_plugin;
      ELSE
        NULL;
    END CASE;
  END LOOP;
  RETURN NULL;
END $$;
CREATE OR REPLACE FUNCTION public.broccoli_contest_inputs_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  IF current_setting('broccoli.restoring', true) = 'on' THEN
    RETURN NULL;
  END IF;
  IF NEW.contest_type IS DISTINCT FROM OLD.contest_type THEN
    UPDATE public.problem SET inputs_version = inputs_version + 1
     WHERE id IN (SELECT p.id FROM public.problem p
                    JOIN public.contest_problem cp ON cp.problem_id = p.id
                   WHERE cp.contest_id = NEW.id
                   ORDER BY p.id FOR NO KEY UPDATE OF p);
  END IF;
  RETURN NULL;
END $$;
"#;

const DOWN: &str = r#"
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
CREATE OR REPLACE FUNCTION public.broccoli_contest_inputs_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  IF current_setting('broccoli.restoring', true) = 'on' THEN
    RETURN NULL;
  END IF;
  IF NEW.contest_type IS DISTINCT FROM OLD.contest_type THEN
    UPDATE public.problem SET inputs_version = inputs_version + 1
     WHERE id IN (SELECT p.id FROM public.problem p
                    JOIN public.contest_problem cp ON cp.problem_id = p.id
                   WHERE cp.contest_id = NEW.id
                   ORDER BY p.id FOR UPDATE OF p);
  END IF;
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

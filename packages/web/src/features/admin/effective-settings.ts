import type { ApiSchemas } from '@broccoli/web-sdk/api';

import type { JsonSchema, JsonSchemaProperty } from '@/components/config/types';

type ConfigEntry = ApiSchemas['PluginConfigResponse'];
type CascadeEntry = ApiSchemas['ConfigCascadeResponse'];
type ConfigSource = ApiSchemas['ConfigSource'];

/** One top-level field of a namespace as a problem reads it. */
export interface EffectiveField {
  key: string;
  prop: JsonSchemaProperty;
  /** What the problem reads; `undefined` when nothing sets it. */
  value: unknown;
  /** The scope whose row sets it, else the plugin-wide row, else `default`. */
  source: ConfigSource;
  /** A scope the caller may not read sets it, so its value is not shown. */
  withheld: boolean;
}

/** A plugin namespace's settings as a problem reads them. */
export interface EffectiveNamespace {
  pluginId: string;
  namespace: string;
  description?: string;
  schema?: JsonSchema;
  /**
   * Whether the plugin's switch is on for this problem. It decides whether
   * the plugin runs only when `switched`.
   */
  enabled: boolean;
  /**
   * Whether the switch decides whether the plugin runs: it has hooks that run
   * only where a scope switches it on. A plugin without any, such as a
   * checker or a language, runs wherever a problem uses it.
   */
  switched: boolean;
  /**
   * The problem never reads these settings: the plugin serves only problem
   * types and checkers this problem does not judge with.
   */
  unusedByProblem: boolean;
  /** The code the namespace's routes answer when this server does not serve it. */
  unavailable?: string;
  /** The cascade names no config for it, so what it reads is unknown. */
  unresolved: boolean;
  fields: EffectiveField[];
}

/**
 * What each plugin namespace at a scope reads, field by field, and where
 * each value comes from: the namespaces and their schemas from the scope's
 * config list, the values and sources from the cascade the server resolves.
 * A namespace with no schema on this server is left out, unless the server
 * says why it does not serve it.
 */
export function effectiveSettings(
  entries: readonly ConfigEntry[],
  cascade: readonly CascadeEntry[],
): EffectiveNamespace[] {
  const resolved = new Map(
    cascade.map((item) => [`${item.plugin_id}\0${item.namespace}`, item]),
  );
  const settings: EffectiveNamespace[] = [];
  for (const entry of entries) {
    const base = {
      pluginId: entry.plugin_id,
      namespace: entry.namespace,
      description: entry.description ?? undefined,
    };
    const item = resolved.get(`${entry.plugin_id}\0${entry.namespace}`);
    const unavailable = entry.unavailable ?? item?.unavailable ?? undefined;
    if (unavailable) {
      settings.push({
        ...base,
        enabled: false,
        switched: item?.has_resource_hooks ?? true,
        unusedByProblem: item?.unused_by_problem ?? false,
        unavailable,
        unresolved: false,
        fields: [],
      });
      continue;
    }
    if (!entry.json_schema) continue;
    const schema = entry.json_schema as JsonSchema;
    if (!item) {
      settings.push({
        ...base,
        schema,
        enabled: false,
        switched: true,
        unusedByProblem: false,
        unresolved: true,
        fields: [],
      });
      continue;
    }
    const { config, fields, withheld, is_enabled } = item.effective;
    const values = (config ?? {}) as Record<string, unknown>;
    settings.push({
      ...base,
      schema,
      enabled: is_enabled,
      switched: item.has_resource_hooks,
      unusedByProblem: item.unused_by_problem,
      unresolved: false,
      fields: Object.entries(schema.properties ?? {}).map(([key, prop]) => ({
        key,
        prop,
        value: values[key],
        source: fields[key] ?? 'default',
        withheld: withheld.includes(key),
      })),
    });
  }
  return settings;
}

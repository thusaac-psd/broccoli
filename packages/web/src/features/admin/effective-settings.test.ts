import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { ApiSchemas } from '@broccoli/web-sdk/api';

import { effectiveSettings } from './effective-settings.ts';

type Entry = ApiSchemas['PluginConfigResponse'];
type Cascade = ApiSchemas['ConfigCascadeResponse'];

const NO_LEVELS = {
  contest_problem: null,
  contest: null,
  problem: null,
  plugin: null,
};

function entry(
  plugin_id: string,
  namespace: string,
  json_schema: Record<string, unknown> | undefined,
  unavailable: string | null = null,
): Entry {
  return {
    plugin_id,
    namespace,
    config: {},
    config_withheld: false,
    unavailable,
    position: 0,
    updated_at: null,
    json_schema,
  };
}

function cascade(
  plugin_id: string,
  namespace: string,
  effective: Partial<Cascade['effective']>,
  has_resource_hooks = true,
  unused_by_problem = false,
): Cascade {
  const view = {
    config: {},
    source: 'default' as const,
    is_enabled: true,
    fields: {},
    withheld: [],
    levels: NO_LEVELS,
    ...effective,
  };
  return {
    plugin_id,
    namespace,
    has_resource_hooks,
    unused_by_problem,
    effective: view,
    inherited: view,
  };
}

const LIMITS = {
  type: 'object',
  properties: {
    stack_mb: { type: 'integer', default: 64 },
    flags: { type: 'string' },
    token: { type: 'string', writeOnly: true },
  },
};

test('each field reads its effective value and the scope that set it, in schema order', () => {
  const [limits] = effectiveSettings(
    [entry('compiler', 'limits', LIMITS)],
    [
      cascade('compiler', 'limits', {
        config: { stack_mb: 256, flags: '-O2' },
        fields: { stack_mb: 'problem', flags: 'plugin', token: 'default' },
      }),
    ],
  );
  assert.equal(limits.pluginId, 'compiler');
  assert.equal(limits.enabled, true);
  assert.deepEqual(
    limits.fields.map(({ key, value, source, withheld }) => ({
      key,
      value,
      source,
      withheld,
    })),
    [
      { key: 'stack_mb', value: 256, source: 'problem', withheld: false },
      { key: 'flags', value: '-O2', source: 'plugin', withheld: false },
      { key: 'token', value: undefined, source: 'default', withheld: false },
    ],
  );
});

test('a field the cascade does not place reads as its default', () => {
  const [limits] = effectiveSettings(
    [entry('compiler', 'limits', LIMITS)],
    [cascade('compiler', 'limits', { config: { stack_mb: 64 } })],
  );
  assert.equal(limits.fields[0].source, 'default');
});

test('a field a hidden scope sets is withheld, not shown as unset', () => {
  const [limits] = effectiveSettings(
    [entry('compiler', 'limits', LIMITS)],
    [
      cascade('compiler', 'limits', {
        fields: { flags: 'plugin' },
        withheld: ['flags'],
      }),
    ],
  );
  const flags = limits.fields.find((field) => field.key === 'flags');
  assert.equal(flags?.withheld, true);
});

test('a plugin switched off here says so', () => {
  const [limits] = effectiveSettings(
    [entry('compiler', 'limits', LIMITS)],
    [cascade('compiler', 'limits', { is_enabled: false })],
  );
  assert.equal(limits.enabled, false);
  assert.equal(limits.switched, true);
});

test('settings the problem never reads say so', () => {
  const [used, unused] = effectiveSettings(
    [entry('compiler', 'limits', LIMITS), entry('duplex', 'limits', LIMITS)],
    [
      cascade('compiler', 'limits', {}),
      cascade('duplex', 'limits', {}, false, true),
    ],
  );
  assert.equal(used.unusedByProblem, false);
  assert.equal(unused.unusedByProblem, true);
});

test('a plugin without hooks the switch gates is not switched by it', () => {
  const [limits] = effectiveSettings(
    [entry('compiler', 'limits', LIMITS)],
    [cascade('compiler', 'limits', { is_enabled: false }, false)],
  );
  assert.equal(limits.switched, false);
});

test('a plugin this server does not serve keeps its place with the code it answers', () => {
  const settings = effectiveSettings(
    [entry('zeta-tools', 'zeta-tools', undefined, 'PLUGIN_NOT_LOADED_HERE')],
    [],
  );
  assert.deepEqual(
    settings.map(({ pluginId, unavailable, fields }) => ({
      pluginId,
      unavailable,
      fields,
    })),
    [
      {
        pluginId: 'zeta-tools',
        unavailable: 'PLUGIN_NOT_LOADED_HERE',
        fields: [],
      },
    ],
  );
});

test('a namespace the cascade does not resolve reads as unresolved, never as defaults', () => {
  const [limits] = effectiveSettings([entry('compiler', 'limits', LIMITS)], []);
  assert.equal(limits.unresolved, true);
  assert.deepEqual(limits.fields, []);
});

test('a namespace with no schema here is left out', () => {
  assert.deepEqual(
    effectiveSettings([entry('gone', 'old', undefined)], []),
    [],
  );
});

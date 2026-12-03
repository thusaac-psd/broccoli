import assert from 'node:assert/strict';
import { test } from 'node:test';

import { filterPlugins } from './filter.ts';

const plugins = [
  { id: 'zeta-tools', enabled: true, fleet: { state: 'loaded' } },
  { id: 'theta-checks', enabled: true, fleet: { state: 'failed' } },
  { id: 'delta-rules', enabled: false, fleet: { state: 'disabled' } },
  { id: 'omega-lang', enabled: true, fleet: { state: 'pending' } },
];
const names: Record<string, string> = {
  'zeta-tools': 'Zeta Toolkit',
  'theta-checks': 'Checkers',
  'delta-rules': 'Delta Contest Rules',
  'omega-lang': 'Omega',
};
const ids = (status: Parameters<typeof filterPlugins>[2], search = '') =>
  filterPlugins(plugins, search, status, (p) => names[p.id]).map((p) => p.id);

test('plugins are found by their shown name or their id', () => {
  assert.deepEqual(ids('all', 'toolkit'), ['zeta-tools']);
  assert.deepEqual(ids('all', 'THETA'), ['theta-checks']);
});

test('plugins filter by enabled, disabled, or needing attention', () => {
  assert.deepEqual(ids('enabled'), [
    'zeta-tools',
    'theta-checks',
    'omega-lang',
  ]);
  assert.deepEqual(ids('disabled'), ['delta-rules']);
  assert.deepEqual(ids('attention'), ['theta-checks', 'omega-lang']);
});

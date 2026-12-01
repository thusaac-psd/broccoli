import assert from 'node:assert/strict';
import { test } from 'node:test';

import { identifierLabel, pluginKeys } from './labels.ts';

const catalog: Record<string, string> = {
  'identifier.contestType.alpha-rules': 'Alpha 赛制',
};
const lookup = (key: string) => catalog[key];

test('an identifier a catalog names shows its name', () => {
  assert.equal(
    identifierLabel(lookup, 'contestType', 'alpha-rules'),
    'Alpha 赛制',
  );
});

test('an identifier no catalog names shows as it is', () => {
  assert.equal(
    identifierLabel(lookup, 'contestType', 'beta-rules'),
    'beta-rules',
  );
});

test('plugin text keys follow the plugin, schema and field', () => {
  assert.equal(
    pluginKeys.description('alpha-gate'),
    'plugin.alpha-gate.description',
  );
  assert.equal(
    pluginKeys.configField(
      'alpha-gate',
      'alpha-gate',
      ['limits', 'seconds'],
      'title',
    ),
    'config.alpha-gate.alpha-gate.limits.seconds.title',
  );
  assert.equal(
    pluginKeys.configField(
      'sample-plugin',
      'sample-plugin',
      ['stations', '3', 'name'],
      'title',
    ),
    'config.sample-plugin.sample-plugin.stations.name.title',
    "every item of an array shares its fields' keys",
  );
});

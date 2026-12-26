import assert from 'node:assert/strict';
import test from 'node:test';

import { contestPluginOrder } from './plugin-order.ts';

const PROVIDERS = [
  { contest_type: 'points', plugin_id: 'points-rules' },
  { contest_type: 'penalty', plugin_id: 'penalty-rules' },
];
const entry = (plugin_id: string, updated_at: string | null = null) => ({
  plugin_id,
  updated_at,
  unavailable: null,
});
const order = (entries: ReturnType<typeof entry>[], type: string | null) =>
  contestPluginOrder(
    entries,
    PROVIDERS,
    type,
    (id) => id,
    (a, b) => a.localeCompare(b),
  );

test("a contest's own type comes first and the rest follow by name", () => {
  assert.deepEqual(
    order([entry('zebra'), entry('penalty-rules'), entry('apple')], 'penalty'),
    ['penalty-rules', 'apple', 'zebra'],
  );
});

test("another type's settings are listed only once some are saved", () => {
  assert.deepEqual(
    order([entry('points-rules'), entry('penalty-rules')], 'penalty'),
    ['penalty-rules'],
  );
  assert.deepEqual(
    order(
      [entry('points-rules', '2026-01-01T00:00:00Z'), entry('penalty-rules')],
      'penalty',
    ),
    ['penalty-rules', 'points-rules'],
  );
});

test('a contest with no type lists every plugin', () => {
  assert.deepEqual(order([entry('points-rules'), entry('apple')], null), [
    'apple',
    'points-rules',
  ]);
});

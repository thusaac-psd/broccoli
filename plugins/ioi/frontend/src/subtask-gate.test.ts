import assert from 'node:assert/strict';
import { test } from 'node:test';

import { gateDependencies } from './subtask-gate.ts';

const task = [
  { name: 'S1', depends_on: [] },
  { name: 'S2', depends_on: ['S1'] },
];

test('a gated subtask names the subtasks it depends on', () => {
  assert.deepEqual(gateDependencies({ name: 'S2', gated: true }, task), ['S1']);
});

test('a subtask that was not gated names nothing', () => {
  assert.equal(gateDependencies({ name: 'S2', gated: false }, task), null);
  assert.equal(gateDependencies({ name: 'S2' }, task), null);
});

test('a gated subtask the task no longer has names no dependency', () => {
  assert.deepEqual(gateDependencies({ name: 'Gone', gated: true }, task), []);
});

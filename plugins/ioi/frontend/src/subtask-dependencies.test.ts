import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  removeSubtask,
  renameSubtask,
  toggleDependency,
} from './subtask-dependencies.ts';

const s = (name: string, depends_on: string[] = []) => ({ name, depends_on });

test('toggling a dependency adds it, and toggling again takes it out', () => {
  const added = toggleDependency([s('A'), s('B')], 1, 'A');
  assert.deepEqual(added, [s('A'), s('B', ['A'])]);
  assert.deepEqual(toggleDependency(added, 1, 'A'), [s('A'), s('B')]);
});

test('renaming a subtask renames every dependency on it', () => {
  assert.deepEqual(
    renameSubtask([s('A'), s('B', ['A']), s('C', ['B'])], 0, 'Z'),
    [s('Z'), s('B', ['Z']), s('C', ['B'])],
  );
});

test('renaming one of two subtasks that share a name keeps the dependency', () => {
  assert.deepEqual(renameSubtask([s('A'), s('A'), s('B', ['A'])], 0, 'Z'), [
    s('Z'),
    s('A'),
    s('B', ['A']),
  ]);
});

test('removing a subtask drops every dependency on it', () => {
  assert.deepEqual(
    removeSubtask([s('A'), s('B', ['A']), s('C', ['A', 'B'])], 0),
    [s('B'), s('C', ['B'])],
  );
});

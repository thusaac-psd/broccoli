import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  removeSubtask,
  renameDependencies,
  toggleDependency,
} from './subtask-dependencies.ts';

const s = (name: string, depends_on: string[] = []) => ({ name, depends_on });

test('toggling a dependency adds it, and toggling again takes it out', () => {
  const added = toggleDependency([s('A'), s('B')], 1, 'A');
  assert.deepEqual(added, [s('A'), s('B', ['A'])]);
  assert.deepEqual(toggleDependency(added, 1, 'A'), [s('A'), s('B')]);
});

/** Types `name` into subtask `index`'s name field, one keystroke at a time. */
function type<T extends { name: string }>(
  subtasks: T[],
  index: number,
  name: string,
) {
  let next = subtasks;
  for (let n = 1; n <= name.length; n++) {
    next = next.map((s, i) =>
      i === index ? { ...s, name: name.slice(0, n) } : s,
    );
  }
  return next;
}

test("retyping a name through another subtask's name keeps the dependency on it", () => {
  const start = [s('S1'), s('S2'), s('S3'), s('S4', ['S3'])];
  const typed = type(start, 2, 'S2b');
  assert.deepEqual(typed[3], s('S4', ['S3']), 'nothing moves while typing');
  assert.deepEqual(renameDependencies(typed, 2, 'S3'), [
    s('S1'),
    s('S2'),
    s('S2b'),
    s('S4', ['S2b']),
  ]);
});

test('a name another subtask still has keeps its dependencies', () => {
  const subtasks = [s('Z'), s('A'), s('B', ['A'])];
  assert.deepEqual(renameDependencies(subtasks, 0, 'A'), subtasks);
});

test('removing a subtask drops every dependency on it', () => {
  assert.deepEqual(
    removeSubtask([s('A'), s('B', ['A']), s('C', ['A', 'B'])], 0),
    [s('B'), s('C', ['B'])],
  );
});

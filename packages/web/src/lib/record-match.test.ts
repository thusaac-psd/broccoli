import assert from 'node:assert/strict';
import { test } from 'node:test';

import { matchContestProblems } from './record-match.ts';

const problems = [
  { value: 12, label: 'Two Sum', detail: 'A' },
  { value: 40, label: 'Graph Paths', detail: 'B' },
  { value: 7, label: 'Bracket Sequence', detail: 'AA' },
];

test('a contest problem is found by its label, its title or its id', () => {
  assert.deepEqual(
    matchContestProblems(problems, 'b').map((p) => p.value),
    [40, 7],
  );
  assert.deepEqual(
    matchContestProblems(problems, 'A').map((p) => p.value),
    [12, 40, 7],
  );
  assert.deepEqual(
    matchContestProblems(problems, 'aa').map((p) => p.value),
    [7],
  );
  assert.deepEqual(
    matchContestProblems(problems, 'sum').map((p) => p.value),
    [12],
  );
  assert.deepEqual(
    matchContestProblems(problems, '#40').map((p) => p.value),
    [40],
  );
  assert.equal(matchContestProblems(problems, '  ').length, 3);
});


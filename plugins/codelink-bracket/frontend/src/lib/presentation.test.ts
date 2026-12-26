import assert from 'node:assert/strict';
import { test } from 'node:test';

import { makeMatch } from './fixtures.test-util.ts';
import { matchPresentation } from './presentation.ts';

test('a player keeps exactly the problems the server lets them open', () => {
  const match = makeMatch({ viewer_problem_ids: [201, 202, 203] });
  assert.deepEqual(matchPresentation(match, false), {
    hideLabels: false,
    allowedProblemIds: [201, 202, 203],
  });
  // The groups say nothing here: only the server's own list does.
  assert.deepEqual(
    matchPresentation(
      {
        ...match,
        state: 'intermission',
        viewer_problem_ids: [],
      },
      false,
    ),
    { hideLabels: true, allowedProblemIds: [] },
  );
});

test('a player without a match sees no problem', () => {
  assert.deepEqual(matchPresentation(undefined, false), {
    hideLabels: true,
    allowedProblemIds: [],
  });
});

test('nothing is held back once the contest is over', () => {
  assert.equal(matchPresentation(makeMatch(), true), null);
  assert.equal(matchPresentation(undefined, true), null);
});

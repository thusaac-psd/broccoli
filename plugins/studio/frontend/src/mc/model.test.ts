import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardFeed } from '../feed/types.ts';
import {
  notUpdatingFor,
  problemCribs,
  sameSubject,
  STALE_MS,
  subjectOf,
} from './model.ts';

test('a shot is about the team it shows or the problem it names', () => {
  assert.deepEqual(subjectOf({ scene: 'team', params: { team: 7 } }), {
    kind: 'team',
    userId: 7,
  });
  assert.deepEqual(subjectOf({ scene: 'board', params: { around: 9 } }), {
    kind: 'team',
    userId: 9,
  });
  assert.deepEqual(
    subjectOf({ scene: 'first-solve', params: { problem: 'C' } }),
    { kind: 'problem', label: 'C' },
  );
  assert.deepEqual(subjectOf({ scene: 'stats', params: { problem: 'D' } }), {
    kind: 'problem',
    label: 'D',
  });
  assert.equal(subjectOf({ scene: 'board', params: { page: 2 } }), null);
  assert.equal(subjectOf({ scene: 'team', params: { team: '7' } }), null);
  assert.equal(subjectOf({ scene: 'hold', params: {} }), null);
  assert.equal(subjectOf(undefined), null);
});

test('subjects compare by what they name', () => {
  assert.ok(
    sameSubject({ kind: 'team', userId: 1 }, { kind: 'team', userId: 1 }),
  );
  assert.ok(
    !sameSubject({ kind: 'team', userId: 1 }, { kind: 'problem', label: 'A' }),
  );
  assert.ok(sameSubject(null, null));
});

test('a problem joins the board’s counts with the desk’s notes by id', () => {
  const board: BoardFeed = {
    held_back: false,
    full: true,
    problems: [
      { id: 10, label: 'A' },
      { id: 11, label: 'B' },
    ],
    rows: [
      {
        user_id: 1,
        username: 't1',
        display_name: 'T1',
        cells: [{ status: 'solved', first_solve: true }, { status: 'untried' }],
      },
    ],
  };
  const [a, b] = problemCribs(board, {
    teams: [],
    problems: [
      {
        problem_id: 11,
        label: 'B',
        title: 'Bridges',
        idea: 'Euler path',
        note: '',
      },
    ],
    limits: { idea: 200, note: 2000 },
  });
  assert.equal(a?.solved, 1);
  assert.equal(a?.idea, '');
  assert.equal(a?.title, undefined);
  assert.equal(b?.title, 'Bridges');
  assert.equal(b?.idea, 'Euler path');
  assert.deepEqual(problemCribs(null, null), []);
});

test('says the page is not updating only once a read is overdue', () => {
  const fresh = { okAt: 1_000, failed: null, dirtySince: null };
  // Live and nothing heard: an old answer is still the news.
  assert.equal(notUpdatingFor([fresh, fresh], true, 60_000, 0), null);
  // Live, a change heard and unread for longer than allowed.
  const behind = { ...fresh, dirtySince: 50_000 };
  assert.equal(notUpdatingFor([fresh, behind], true, 60_000, 0), 10_000);
  assert.equal(
    notUpdatingFor([fresh, behind], true, 50_000 + STALE_MS - 1, 0),
    null,
  );
  // A failing read ages from its last answer, stream or not.
  const failing = { ...fresh, failed: 0 };
  assert.equal(notUpdatingFor([fresh, failing], true, 13_000, 0), 12_000);
  // Polling: every read is as old as its last answer.
  assert.equal(notUpdatingFor([fresh], false, 3_000, 0), null);
  assert.equal(notUpdatingFor([fresh], false, 7_000, 0), 6_000);
  // Never answered: as old as the page.
  const never = { okAt: null, failed: 0, dirtySince: null };
  assert.equal(notUpdatingFor([never], false, 9_000, 2_000), 7_000);
});

import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardFeed } from '../feed/types.ts';
import { problemCribs, sameSubject, subjectOf, subjectOnAir } from './model.ts';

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
  assert.equal(a?.counted, true);
  assert.deepEqual(problemCribs(null, null), []);
  // Standings the contest hides count nothing, not zero.
  const [hidden] = problemCribs({ ...board, full: false, rows: [] }, null);
  assert.equal(hidden?.counted, false);
});

test('on the ceremony, the MC follows the team the presenter is on', () => {
  const ceremony = {
    started: true,
    ended: false,
    problems: [],
    rows: [],
    focus: { user_id: 7, moment: 'armed' as const },
  };
  assert.deepEqual(subjectOnAir({ scene: 'ceremony', params: {} }, ceremony), {
    kind: 'team',
    userId: 7,
  });
  assert.equal(
    subjectOnAir(
      { scene: 'ceremony', params: {} },
      { ...ceremony, started: false },
    ),
    null,
  );
  assert.deepEqual(
    subjectOnAir({ scene: 'team', params: { team: 3 } }, ceremony),
    { kind: 'team', userId: 3 },
  );
});

test('a replay is about its team', () => {
  assert.deepEqual(
    subjectOf({ scene: 'replay', params: { team: 7, verdict_at_ms: 1 } }),
    { kind: 'team', userId: 7 },
  );
});

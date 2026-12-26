import assert from 'node:assert/strict';
import { test } from 'node:test';

import { audienceKey, hasMedal, phaseKey } from './board-view.ts';

test('an ended board is final only once nothing is still being judged', () => {
  assert.equal(
    phaseKey({ phase: 'after', live: true }),
    'ioi.scoreboard.phase.judging',
  );
  assert.equal(
    phaseKey({ phase: 'after', live: false }),
    'ioi.scoreboard.phase.after',
  );
});

test('a running board says whose scores it shows', () => {
  const row = {
    rank: null,
    user_id: 2,
    username: 'alice',
    display_name: 'Alice',
  };
  const own = {
    phase: 'during',
    live: true,
    feedback_level: 'full',
    scoreboard_visibility: 'admins_only',
    full_board: false,
    rankings: [{ ...row, total_score: 40 }],
  } as const;
  const board = { ...own, rankings: [...own.rankings] };
  assert.equal(audienceKey(board), 'ioi.scoreboard.ownScoresOnly');
  assert.equal(
    audienceKey({ ...board, feedback_level: 'none', rankings: [row] }),
    'ioi.scoreboard.scoresWithheld',
  );
  // Staff read every score of a board contestants may not.
  assert.equal(
    audienceKey({ ...board, full_board: true }),
    'ioi.scoreboard.contestantsSeeOwn',
  );
  assert.equal(
    audienceKey({
      ...board,
      full_board: true,
      scoreboard_visibility: 'all_contest_viewers',
    }),
    'ioi.scoreboard.fullLiveVisible',
  );
  assert.equal(audienceKey({ ...board, phase: 'after' }), null);
});

test('a medal takes points, not only a shared first place', () => {
  assert.equal(hasMedal(1, 0), false);
  assert.equal(hasMedal(1, 40), true);
  assert.equal(hasMedal(4, 40), false);
  assert.equal(hasMedal(null, 40), false);
});

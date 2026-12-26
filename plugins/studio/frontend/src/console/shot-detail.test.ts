import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardFeed } from '../feed/types.ts';
import { shotDetail } from './shot-detail.ts';

const board: BoardFeed = {
  held_back: false,
  full: true,
  problems: [],
  rows: [1, 2].map((id) => ({
    user_id: id,
    username: `u${id}`,
    display_name: `Team ${id}`,
    cells: [],
  })),
};

test('a shot is told by the team, problem, person or slate it shows', () => {
  for (const [scene, params, detail] of [
    ['team', { team: 1 }, 'Team 1'],
    ['board', { around: 2 }, 'Team 2'],
    ['split', { teams: [1, 2] }, 'Team 1 · Team 2'],
    ['team', { team: 9 }, '#9'],
    ['first-solve', { problem: 'C' }, 'C'],
    ['lower-third', { name: 'Li Hua', role: 'Host' }, 'Li Hua'],
    ['slate', { slate: 4, version: 2 }, 'Lunch'],
    ['board', { page: 2 }, null],
  ] as const) {
    assert.equal(
      shotDetail({ scene, params }, board, [{ id: 4, name: 'Lunch' }]),
      detail,
      scene,
    );
  }
});

import assert from 'node:assert/strict';
import { test } from 'node:test';

import { findTeams } from '../console/model.ts';
import { seatLabel, type Seats, teamMatch } from './team-search.ts';
import type { BoardRow } from './types.ts';
import { wallTeams } from './wall.ts';

const row = (user_id: number, over: Partial<BoardRow> = {}): BoardRow => ({
  user_id,
  username: `u${user_id}`,
  display_name: `Team ${user_id}`,
  cells: [],
  ...over,
});

const rows = [
  row(1, { display_name: 'Rocket', members: ['Li Hua'] }),
  row(2, { username: 'peking2', short_name: 'PKU' }),
  row(3, { organization: 'Peking University' }),
  row(4),
];
const seats: Seats = new Map([[4, { room: 'A', seat: '12' }]]);

test('the standings and the wall find the same teams for every kind of search', () => {
  for (const [query, found] of [
    ['rocket', [1]],
    ['li hua', [1]],
    ['pku', [2]],
    ['peking', [2, 3]],
    ['a 12', [4]],
    ['ＰＫＵ', [2]],
    ['nobody', []],
  ] as const) {
    const wall = wallTeams(rows, {
      filter: 'all',
      around: null,
      suggested: [],
      school: null,
      query,
      seats,
    });
    assert.deepEqual(
      wall.map((r) => r.user_id),
      found,
      query,
    );
    assert.deepEqual(
      findTeams(rows, query, rows.length, seats)
        .map((r) => r.user_id)
        .sort(),
      found,
      query,
    );
  }
});

test('a start of a name answers better than one inside it', () => {
  assert.equal(teamMatch(rows[2]!, 'peking'), 2);
  assert.equal(teamMatch(rows[2]!, 'university'), 1);
  assert.equal(teamMatch(rows[2]!, 'x'), 0);
});

test('a seat reads with its room where it has one', () => {
  assert.equal(seatLabel({ room: 'A', seat: '12' }), 'A 12');
  assert.equal(seatLabel({ room: null, seat: '7' }), '7');
  assert.equal(seatLabel(undefined), null);
});

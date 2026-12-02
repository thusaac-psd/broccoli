import assert from 'node:assert/strict';
import { test } from 'node:test';

import { standingsTable } from './export-table.ts';
import type { StandingsResponse } from './types.ts';

const HEADERS = {
  rank: 'Rank',
  username: 'Username',
  displayName: 'Display name',
  solved: 'Solved',
  penalty: 'Penalty',
  attempts: (label: string) => `${label} attempts`,
  time: (label: string) => `${label} time`,
};

test('the export table holds the real values, one problem column pair each', () => {
  const table = standingsTable(
    {
      problem_labels: ['A', 'B'],
      rows: [
        {
          rank: 1,
          user_id: 2,
          username: 'alice',
          display_name: 'Alice',
          solved: 1,
          penalty: 23,
          problems: { A: { attempts: 2, solved: true, time: 3 } },
        },
        {
          rank: null,
          user_id: 3,
          username: 'bob',
          solved: 0,
          penalty: 0,
          problems: { B: { attempts: 1, solved: false, pending: 2 } },
        },
      ],
    } as unknown as StandingsResponse,
    HEADERS,
  );
  assert.deepEqual(table.columns, [
    'Rank',
    'Username',
    'Display name',
    'Solved',
    'Penalty',
    'A attempts',
    'A time',
    'B attempts',
    'B time',
  ]);
  assert.deepEqual(table.rows, [
    [1, 'alice', 'Alice', 1, 23, 2, 3, 0, null],
    [null, 'bob', null, 0, 0, 0, null, 1, null],
  ]);
});

import assert from 'node:assert/strict';
import { test } from 'node:test';

import { exportLabel, standingsTable } from './export-table.ts';

const HEADERS = {
  rank: 'Rank',
  disqualified: 'DQ',
  username: 'Username',
  displayName: 'Display name',
  organization: 'School',
  members: 'Members',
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
          members: ['Ann', 'Bo'],
          organization: 'Tsinghua University',
          solved: 1,
          penalty: 23,
          problems: { A: { attempts: 2, solved: true, time: 3 } },
        },
        {
          rank: null,
          user_id: 3,
          username: 'bob',
          display_name: 'Bob',
          solved: 0,
          penalty: 0,
          problems: { B: { attempts: 1, solved: false, pending: 2 } },
        },
        {
          rank: null,
          user_id: 4,
          username: 'carol',
          display_name: 'Carol',
          solved: 1,
          penalty: 5,
          problems: { A: { attempts: 0, solved: true, time: 5 } },
          disqualified: true,
        },
      ],
    },
    HEADERS,
  );
  assert.deepEqual(table.columns, [
    'Rank',
    'Username',
    'Display name',
    'School',
    'Members',
    'Solved',
    'Penalty',
    'A attempts',
    'A time',
    'B attempts',
    'B time',
  ]);
  assert.deepEqual(table.rows, [
    [
      1,
      'alice',
      'Alice',
      'Tsinghua University',
      'Ann; Bo',
      1,
      23,
      2,
      3,
      0,
      null,
    ],
    [null, 'bob', 'Bob', null, null, 0, 0, 0, null, 1, null],
    ['DQ', 'carol', 'Carol', null, null, 1, 5, 0, 5, 0, null],
  ]);
});

test('an organizer board that is live over a freeze labels its export as live', () => {
  const live = exportLabel(
    { contestants_frozen_since_ms: 1_700_000_000_000 },
    'Export live CSV',
  );
  assert.equal(live, 'Export live CSV');
});

test('a board everyone shares keeps the default export label', () => {
  const shared = exportLabel(
    { contestants_frozen_since_ms: null },
    'Export live CSV',
  );
  assert.equal(shared, undefined);
});

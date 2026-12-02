import assert from 'node:assert/strict';
import { test } from 'node:test';

import { standingsTable } from './export-table.ts';
import type { StandingsResponse } from './types.ts';

test('the export table holds points, credits and times as numbers', () => {
  const table = standingsTable(
    {
      problems: [
        { problem_id: 7, label: 'A', points: 10, remaining: 0, awards: [] },
        { problem_id: 9, label: 'B', points: 20, remaining: 1, awards: [] },
      ],
      rows: [
        {
          user_id: 2,
          username: 'alice',
          display_name: 'Alice',
          credited: 1,
          score: 10,
          accepted: 2,
          qualification_verdict: 'qualified',
          qualified_at_seconds: 3600,
          problems: {
            '7': {
              submission_id: 1,
              time_seconds: 600,
              status: 'credited',
              slot: 1,
            },
            '9': {
              submission_id: 2,
              time_seconds: 900,
              status: 'slots_full',
              slot: null,
            },
          },
        },
        {
          user_id: 3,
          username: 'bob',
          credited: 0,
          score: 0,
          accepted: 0,
          qualification_verdict: null,
          qualified_at_seconds: null,
          problems: {},
        },
      ],
    } as unknown as StandingsResponse,
    {
      username: 'Username',
      displayName: 'Display name',
      points: 'Points',
      credited: 'Credited',
      solved: 'Solved',
      qualification: 'Qualification',
      qualificationTime: 'Qualification time',
      problemStatus: (label) => `${label} status`,
      problemTime: (label) => `${label} time`,
      qualificationOf: (row) => row.qualification_verdict,
      creditStatus: (status) => status,
    },
  );
  assert.deepEqual(table.columns, [
    'Username',
    'Display name',
    'Points',
    'Credited',
    'Solved',
    'Qualification',
    'Qualification time',
    'A status',
    'A time',
    'B status',
    'B time',
  ]);
  assert.deepEqual(table.rows, [
    [
      'alice',
      'Alice',
      10,
      1,
      2,
      'qualified',
      3600,
      'credited',
      600,
      'slots_full',
      900,
    ],
    ['bob', null, 0, 0, 0, null, null, null, null, null, null],
  ]);
});

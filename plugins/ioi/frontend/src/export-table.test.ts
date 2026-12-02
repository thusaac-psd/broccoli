import assert from 'node:assert/strict';
import { test } from 'node:test';

import { scoreboardTable } from './export-table.ts';
import type { ScoreboardResponse } from './types.ts';

const HEADERS = {
  rank: 'Rank',
  username: 'Username',
  displayName: 'Display name',
  totalScore: 'Total score',
  totalTime: 'Total time',
  score: (label: string) => `${label} score`,
};

test('the export table holds each score as a number, and nothing a viewer may not see', () => {
  const table = scoreboardTable(
    {
      problems: [
        { problem_id: 7, label: 'A' },
        { problem_id: 9, label: 'B' },
      ],
      rankings: [
        {
          rank: 1,
          user_id: 2,
          username: 'alice',
          display_name: 'Alice',
          total_score: 140,
          total_time_seconds: 600,
          problems: [{ problem_id: 7, score: 100, max_score: 100 }],
        },
        { rank: null, user_id: 3, username: 'bob' },
      ],
    } as unknown as ScoreboardResponse,
    HEADERS,
  );
  assert.deepEqual(table.columns, [
    'Rank',
    'Username',
    'Display name',
    'Total score',
    'Total time',
    'A score',
    'B score',
  ]);
  assert.deepEqual(table.rows, [
    [1, 'alice', 'Alice', 140, 600, 100, 0],
    [null, 'bob', null, null, null, null, null],
  ]);
});

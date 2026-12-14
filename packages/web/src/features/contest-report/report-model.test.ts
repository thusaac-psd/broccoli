import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  breakdownTable,
  type ContestReport,
  niceTicks,
  reportOutcomes,
  reportTotals,
  textWidth,
  timelineSvg,
  timelineTable,
} from './report-model.ts';

const MIN = 60_000;

const report: Pick<
  ContestReport,
  'problems' | 'submitters' | 'timeline' | 'title'
> = {
  title: 'Final <round>',
  submitters: 3,
  problems: [
    {
      problem_id: 1,
      label: 'A',
      title: 'Apples',
      submissions: 6,
      attempted_users: 3,
      solved_users: 2,
      first_solve_ms: 12 * MIN + 59_999,
      outcomes: [
        { outcome: 'WrongAnswer', count: 3 },
        { outcome: 'Accepted', count: 2 },
        { outcome: 'Pending', count: 1 },
      ],
    },
    {
      problem_id: 2,
      label: 'B',
      title: 'Bananas',
      submissions: 3,
      attempted_users: 1,
      solved_users: 0,
      first_solve_ms: null,
      outcomes: [
        { outcome: 'PartiallyCorrect', count: 1 },
        { outcome: 'CompilationError', count: 1 },
        { outcome: 'TimeLimitExceeded', count: 1 },
      ],
    },
  ],
  timeline: {
    bucket_ms: 10 * MIN,
    buckets: [
      { start_ms: 0, submissions: 4, accepted: 0 },
      { start_ms: 10 * MIN, submissions: 5, accepted: 2 },
    ],
  },
};

test('outcomes list the host verdicts in order, a plugin verdict after, pending last', () => {
  assert.deepEqual(reportOutcomes(report), [
    'Accepted',
    'WrongAnswer',
    'TimeLimitExceeded',
    'CompilationError',
    'PartiallyCorrect',
    'Pending',
  ]);
});

test('totals count every problem', () => {
  assert.deepEqual(reportTotals(report), {
    submissions: 9,
    accepted: 2,
    pending: 1,
    solvedProblems: 1,
  });
});

test('the breakdown has a row per problem and a totals row', () => {
  const table = breakdownTable(report, {
    label: 'Label',
    problem: 'Problem',
    submissions: 'Submissions',
    tried: 'Tried',
    solved: 'Solved',
    firstSolve: 'First solve (min)',
    total: 'Total',
    outcome: (o) => `#${o}`,
  });
  assert.deepEqual(table.columns.slice(6), [
    '#Accepted',
    '#WrongAnswer',
    '#TimeLimitExceeded',
    '#CompilationError',
    '#PartiallyCorrect',
    '#Pending',
  ]);
  assert.deepEqual(table.rows, [
    ['A', 'Apples', 6, 3, 2, 12, 2, 3, 0, 0, 0, 1],
    ['B', 'Bananas', 3, 1, 0, null, 0, 0, 1, 1, 1, 0],
    ['Total', null, 9, 3, null, null, 2, 3, 1, 1, 1, 1],
  ]);
});

test('the timeline table counts each slice in minutes', () => {
  const table = timelineTable(report, {
    minute: 'Minute',
    submissions: 'Submissions',
    accepted: 'Accepted',
    rejected: 'Not accepted',
  });
  assert.deepEqual(table.rows, [
    [0, 4, 0, 4],
    [10, 5, 2, 3],
  ]);
});

test('round ticks cover the largest count', () => {
  assert.deepEqual(niceTicks(0), [0, 1]);
  assert.deepEqual(niceTicks(9), [0, 2, 4, 6, 8, 10]);
  assert.deepEqual(niceTicks(100), [0, 20, 40, 60, 80, 100]);
});

test('the chart is a standalone SVG with its text escaped', () => {
  const svg = timelineSvg(report, {
    title: 'Submissions over time',
    accepted: 'Accepted',
    rejected: 'Not accepted',
    axis: 'Contest time (min)',
  });
  assert.match(svg, /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg"/u);
  assert.ok(svg.includes('Final &lt;round&gt;'));
  assert.ok(!svg.includes('<round>'));
  assert.ok(svg.endsWith('</svg>'));
});

test('wide characters are measured wider than Latin ones', () => {
  assert.equal(textWidth('通过', 12), 24);
  assert.equal(textWidth('ab', 10), 12);
});

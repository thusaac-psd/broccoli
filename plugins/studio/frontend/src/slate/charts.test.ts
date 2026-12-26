import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { BoardCell, BoardFeed, BoardRow } from '../feed/types.ts';
import {
  leaderLines,
  niceScale,
  problemBars,
  scoreSpread,
  solveLine,
  spreadLabels,
} from './charts.ts';

const row = (id: number, cells: BoardCell[]): BoardRow => ({
  user_id: id,
  username: `t${id}`,
  display_name: `Team ${id}`,
  cells,
});

const board = (
  rows: BoardRow[],
  extra: Partial<BoardFeed> = {},
): BoardFeed => ({
  held_back: false,
  full: true,
  problems: [
    { id: 1, label: 'A' },
    { id: 2, label: 'B' },
  ],
  rows,
  ...extra,
});

const untried: BoardCell = { status: 'untried' };

test('a try the frozen board holds back counts nowhere; one with a shown rejection counts as tried', () => {
  const frozen = board(
    [
      row(1, [{ status: 'solved', solved_minute: 10 }, untried]),
      // Tried in the freeze only: the board shows no result.
      row(2, [{ status: 'pending', pending: 1 }, untried]),
      // Rejected before the freeze, tried again in it.
      row(3, [{ status: 'pending', rejected: 1, pending: 1 }, untried]),
      row(4, [{ status: 'rejected', rejected: 2 }, untried]),
    ],
    { held_back: true, holds_from_seconds: 3600 },
  );
  const [a, b] = problemBars(frozen)!;
  assert.deepEqual(
    { solved: a!.solved, partial: a!.partial, tried: a!.tried },
    { solved: 1, partial: 0, tried: 3 },
  );
  assert.equal(b!.tried, 0);
});

test('a board of the reader’s own row draws no chart', () => {
  const own = board([row(1, [untried, untried])], { full: false });
  assert.equal(problemBars(own), null);
  assert.equal(solveLine(own), null);
});

test('solves step up at the minute each landed', () => {
  const line = solveLine(
    board([
      row(1, [
        { status: 'solved', solved_minute: 30 },
        { status: 'solved', solved_minute: 12 },
      ]),
      row(2, [{ status: 'solved', solved_minute: 30 }, untried]),
    ]),
  );
  assert.deepEqual(line, {
    steps: [
      [0, 0],
      [12, 1],
      [30, 3],
    ],
    total: 3,
  });
});

test('a board that cannot say when solves came, or scores problems, draws no line', () => {
  assert.equal(
    solveLine(board([row(1, [{ status: 'solved' }, untried])])),
    null,
  );
  const scoredBoard = board(
    [row(1, [{ status: 'partial', score: 40 }, untried])],
    {
      problems: [
        { id: 1, label: 'A', max_score: 100 },
        { id: 2, label: 'B', max_score: 100 },
      ],
    },
  );
  assert.equal(solveLine(scoredBoard), null);
  // Its bars still draw, the partial score in its own share.
  assert.equal(problemBars(scoredBoard)![0]!.partial, 1);
});

test('an axis tops out at a round count', () => {
  assert.deepEqual(niceScale(0), { top: 4, step: 1 });
  assert.deepEqual(niceScale(7), { top: 8, step: 2 });
  assert.deepEqual(niceScale(187), { top: 200, step: 50 });
  // Teams and problems are counted whole: the first solves of a contest
  // never label an axis with half a problem.
  assert.deepEqual(niceScale(1), { top: 1, step: 1 });
  assert.deepEqual(niceScale(2), { top: 2, step: 1 });
  assert.deepEqual(niceScale(3, 10), { top: 3, step: 1 });
});

test('a scored board spreads its teams over the scores a team can reach', () => {
  const scoredRow = (id: number, score?: number): BoardRow => ({
    ...row(id, [untried, untried]),
    ...(score === undefined ? {} : { score }),
  });
  const problems = [
    { id: 1, label: 'A', max_score: 100 },
    { id: 2, label: 'B', max_score: 100 },
  ];
  const spread = scoreSpread(
    board(
      [
        scoredRow(1, 200),
        scoredRow(2, 140),
        scoredRow(3, 19),
        scoredRow(4, 0),
        scoredRow(5),
      ],
      { problems },
    ),
  )!;
  // 0 to 200 in bands of 20; a full score sits in the last band.
  assert.equal(spread.step, 20);
  assert.equal(spread.top, 200);
  assert.deepEqual(spread.teams, [3, 0, 0, 0, 0, 0, 0, 1, 0, 1]);
  // A board that solves problems, or keeps its rows to itself, has none.
  assert.equal(scoreSpread(board([scoredRow(1)])), null);
  assert.equal(
    scoreSpread(board([scoredRow(1, 50)], { problems, full: false })),
    null,
  );
});

test('the leaders are the board’s first rows, each with its solves by minute, and a held try counts nowhere', () => {
  const lines = leaderLines(
    board([
      row(1, [
        { status: 'solved', solved_minute: 40 },
        { status: 'solved', solved_minute: 12 },
      ]),
      row(2, [{ status: 'solved', solved_minute: 12 }, { status: 'pending' }]),
      row(3, [untried, untried]),
    ]),
    2,
  )!;
  assert.deepEqual(
    lines.map((line) => [line.id, line.name, line.total, line.steps]),
    [
      [
        1,
        'Team 1',
        2,
        [
          [0, 0],
          [12, 1],
          [40, 2],
        ],
      ],
      [
        2,
        'Team 2',
        1,
        [
          [0, 0],
          [12, 1],
        ],
      ],
    ],
  );
  assert.equal(
    leaderLines(board([row(1, [{ status: 'solved' }, untried])]), 4),
    null,
  );
  assert.equal(leaderLines(board([]), 4), null);
});

test('leaders carry the board’s rank, shared on a tie, and its penalty', () => {
  const tied = (id: number, penalty: number): BoardRow => ({
    ...row(id, [{ status: 'solved', solved_minute: 30 }]),
    rank: 1,
    solved: 1,
    penalty_minutes: penalty,
  });
  const lines = leaderLines(
    board([
      tied(1, 30),
      tied(2, 30),
      { ...row(3, [untried]), rank: 3, penalty_minutes: 0 },
      row(4, [untried]),
    ]),
    4,
  )!;
  assert.deepEqual(
    lines.map((line) => [line.rank, line.penalty]),
    [
      [1, 30],
      [1, 30],
      [3, 0],
      [4, undefined],
    ],
  );
});

test('a scored contest’s leaders carry their score and no steps', () => {
  const lines = leaderLines(
    board([{ ...row(1, [untried, untried]), score: 170 }], {
      problems: [
        { id: 1, label: 'A', max_score: 100 },
        { id: 2, label: 'B', max_score: 100 },
      ],
    }),
    4,
  )!;
  assert.deepEqual(lines, [
    { id: 1, name: 'Team 1', rank: 1, steps: [], total: 170 },
  ]);
});

test('end labels move apart just enough, keeping their order', () => {
  assert.deepEqual(
    spreadLabels([100, 100, 300, 110], 30, 400),
    [100, 130, 300, 160],
  );
  assert.deepEqual(spreadLabels([0, 50], 30, 400), [0, 50]);
  // Three teams still on nothing: their labels stack up from the axis, not
  // down past it.
  assert.deepEqual(
    spreadLabels([50, 400, 400, 400], 30, 400),
    [50, 340, 370, 400],
  );
});

test('a disqualified team counts in no chart', () => {
  const solved: BoardCell = { status: 'solved', solved_minute: 5 };
  const rows = [
    row(1, [solved, untried]),
    { ...row(2, [solved, solved]), disqualified: true },
  ];
  assert.equal(problemBars(board(rows))![0]!.tried, 1);
  assert.equal(solveLine(board(rows))!.total, 1);
  assert.deepEqual(
    leaderLines(board(rows), 4)!.map((line) => line.id),
    [1],
  );
  const problems = [{ id: 1, label: 'A', max_score: 100 }];
  const spread = scoreSpread(
    board(
      rows.map((each) => ({ ...each, score: 50 })),
      { problems },
    ),
  )!;
  assert.equal(
    spread.teams.reduce((sum, teams) => sum + teams, 0),
    1,
  );
});

test('a contest that hides its results draws no chart of zeros', () => {
  const problems = [{ id: 1, label: 'A', max_score: 100 }];
  const hidden = board([row(1, [untried]), row(2, [untried])], {
    problems,
    problem_results_hidden: true,
  });
  assert.equal(problemBars(hidden), null);
  assert.equal(scoreSpread(hidden), null);
  assert.equal(leaderLines(hidden, 4), null);
});

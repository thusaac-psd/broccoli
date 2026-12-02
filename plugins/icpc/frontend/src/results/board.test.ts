import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  appliedAt,
  beatAbove,
  beatOfTeam,
  buildBeats,
  createBoard,
  displayRanks,
  finalFirstSolves,
  finalStandings,
  medalFor,
  pendingCells,
  type ResolverResponse,
  seek,
} from './board.ts';

const team = (i: number) => ({
  user_id: i + 1,
  username: `t${i}`,
  display_name: `Team ${i}`,
});

// Three teams, frozen: t0 (1 solved), t1 and t2 (0 solved, one pending
// each). t2 solves its pending problem first and overtakes t0 on penalty;
// t1 fails its own.
const DATA: ResolverResponse = {
  revealed: false,
  judging: false,
  frozen_since_ms: 0,
  penalty_minutes: 20,
  problem_labels: ['A', 'B'],
  teams: [team(0), team(1), team(2)],
  initial: [
    {
      team: 0,
      score: { solved: 1, penalty: 100 },
      cells: [
        {
          attempts: 0,
          solved: true,
          time: 100,
          penalty: 100,
          first_solve: true,
        },
        null,
      ],
    },
    {
      team: 1,
      score: { solved: 0, penalty: 0 },
      cells: [null, { attempts: 0, solved: false, pending: 1 }],
    },
    {
      team: 2,
      score: { solved: 0, penalty: 0 },
      cells: [null, { attempts: 0, solved: false, pending: 2 }],
    },
  ],
  steps: [
    {
      kind: 'reveal',
      team: 2,
      problem: 1,
      from: 2,
      to: 1,
      cell: {
        attempts: 1,
        solved: true,
        time: 250,
        penalty: 270,
        first_solve: true,
      },
      score: { solved: 1, penalty: 270 },
    },
    {
      kind: 'reveal',
      team: 1,
      problem: 1,
      from: 2,
      to: 2,
      cell: { attempts: 1, solved: false },
      score: { solved: 0, penalty: 0 },
    },
    { kind: 'finalize', team: 1, position: 2, rank: 3 },
    { kind: 'finalize', team: 2, position: 1, rank: 2 },
    { kind: 'finalize', team: 0, position: 0, rank: 1 },
  ],
};

test('seeking forward replays the steps and back restores the frozen board', () => {
  const board = createBoard(DATA);
  seek(board, DATA.steps, 1);
  assert.deepEqual(board.order, [0, 2, 1]);
  assert.deepEqual(board.position, [0, 2, 1]);
  assert.equal(board.cells[2][1]?.solved, true);

  seek(board, DATA.steps, DATA.steps.length);
  assert.deepEqual(board.finalRank, [1, 3, 2]);

  seek(board, DATA.steps, 0);
  assert.deepEqual(board.order, [0, 1, 2]);
  assert.deepEqual(board.position, [0, 1, 2]);
  assert.equal(board.cells[2][1]?.pending, 2);
  assert.deepEqual(board.finalRank, [null, null, null]);
  assert.equal(board.undo.length, 0);
});

test('equal scores show a shared rank and the next rank skips', () => {
  const board = createBoard(DATA);
  assert.deepEqual(displayRanks(board), [1, 2, 2]);
  seek(board, DATA.steps, 1);
  assert.deepEqual(displayRanks(board), [1, 2, 3]);
});

test('every reveal is two presses, and medal teams earn an award beat', () => {
  const firstSolves = finalFirstSolves(DATA);
  assert.deepEqual(firstSolves, [1, 0, 1]);
  const beats = buildBeats(DATA.steps, firstSolves, {
    medals: { gold: 1, silver: 0, bronze: 0 },
    honourFirstSolves: false,
  });
  assert.deepEqual(
    beats.map((b) => `${b.kind}:${b.step}`),
    [
      'arm:0',
      'resolve:0',
      'arm:1',
      'resolve:1',
      'finalize:2',
      'finalize:3',
      'finalize:4',
      'award:4',
    ],
  );
  // An armed cell is not yet applied; its result is.
  assert.equal(appliedAt(beats, 0, DATA.steps.length), 0);
  assert.equal(appliedAt(beats, 1, DATA.steps.length), 1);
  assert.equal(appliedAt(beats, -1, DATA.steps.length), 0);
  assert.equal(appliedAt(beats, beats.length, DATA.steps.length), 5);

  const honoured = buildBeats(DATA.steps, firstSolves, {
    medals: { gold: 1, silver: 0, bronze: 0 },
    honourFirstSolves: true,
  });
  assert.ok(honoured.some((b) => b.kind === 'award' && b.step === 3));
});

test('a presentation can start above a position, or at a team', () => {
  const beats = buildBeats(DATA.steps, [0, 0, 0], {
    medals: { gold: 0, silver: 0, bronze: 0 },
    honourFirstSolves: false,
  });
  // Above position 2 (the top two places): t2 and t1 at the bottom are done.
  const start = beats[beatAbove(beats, DATA.steps, 2)];
  assert.deepEqual(start, { kind: 'finalize', step: 3 });
  // The champion is always honoured, so its finalize beat is second to last.
  assert.equal(beatOfTeam(beats, DATA.steps, 0), beats.length - 2);
  assert.equal(beatOfTeam(beats, DATA.steps, 1), 2);
});

test('medals follow the final rank', () => {
  const medals = { gold: 1, silver: 2, bronze: 1 };
  assert.equal(medalFor(1, medals), 'gold');
  assert.equal(medalFor(3, medals), 'silver');
  assert.equal(medalFor(4, medals), 'bronze');
  assert.equal(medalFor(5, medals), null);
});

test('pending cells are counted per cell and per team', () => {
  assert.deepEqual(pendingCells(DATA), { cells: 2, teams: 2 });
});

test('the final standings are where the ceremony ends', () => {
  const standings = finalStandings(DATA);
  assert.deepEqual(
    standings.map((s) => [s.team, s.rank, s.frozenPosition]),
    [
      [0, 1, 0],
      [2, 2, 2],
      [1, 3, 1],
    ],
  );
});

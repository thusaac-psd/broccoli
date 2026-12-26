import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  appliedAt,
  beatAbove,
  beatOfTeam,
  boardFingerprint,
  buildBeats,
  carriedBeat,
  createBoard,
  displayRanks,
  finalStandings,
  finalTally,
  medalFor,
  medalLines,
  pendingCells,
  type ResolverResponse,
  restingBeat,
  type Score,
  seek,
  shownMedalLines,
  spotOf,
} from './board.ts';

const team = (i: number) => ({
  user_id: i + 1,
  username: `t${i}`,
  display_name: `Team ${i}`,
});

/** The score of a team with at most one solve, at its first try. */
const score = (solved: number, penalty: number): Score => ({
  solved,
  penalty,
  solve_minutes_latest_first: solved ? [penalty] : [],
});

// Three teams, frozen: t0 (1 solved), t1 and t2 (0 solved, one pending
// each). t2 solves its pending problem first and overtakes t0 on penalty;
// t1 fails its own.
const DATA: ResolverResponse = {
  revealed: false,
  ceremony: null,
  judging: false,
  frozen_since_ms: 0,
  penalty_minutes: 20,
  problem_labels: ['A', 'B'],
  teams: [team(0), team(1), team(2)],
  initial: [
    {
      team: 0,
      score: score(1, 100),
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
      score: score(0, 0),
      cells: [null, { attempts: 0, solved: false, pending: 1 }],
    },
    {
      team: 2,
      score: score(0, 0),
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
      score: score(1, 270),
    },
    {
      kind: 'reveal',
      team: 1,
      problem: 1,
      from: 2,
      to: 2,
      cell: { attempts: 1, solved: false },
      score: score(0, 0),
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
  const tally = finalTally(DATA);
  assert.deepEqual(tally.firstSolves, [1, 0, 1]);
  assert.deepEqual(tally.solved, [1, 0, 1]);
  const beats = buildBeats(DATA.steps, tally, {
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

  const honoured = buildBeats(DATA.steps, tally, {
    medals: { gold: 1, silver: 0, bronze: 0 },
    honourFirstSolves: true,
  });
  assert.ok(honoured.some((b) => b.kind === 'award' && b.step === 3));
});

test('a presentation can start above a position, or at a team', () => {
  const beats = buildBeats(DATA.steps, finalTally(DATA), {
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

// The same cases as `the_medals_are_the_stages` in `src/ceremony.rs`.
test('medals go by final rank', () => {
  const medals = { gold: 1, silver: 2, bronze: 1 };
  assert.equal(medalFor(1, 3, medals), 'gold');
  assert.equal(medalFor(2, 3, medals), 'silver');
  assert.equal(medalFor(3, 3, medals), 'silver');
  assert.equal(medalFor(4, 1, medals), 'bronze');
  assert.equal(medalFor(5, 1, medals), null);
  // A team that solved nothing earns no medal, whatever its rank.
  assert.equal(medalFor(1, 0, medals), null);
  assert.equal(medalFor(4, 0, medals), null);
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

// Two teams tied on nothing: a has a pending cell, b has none, so b is
// finalized first, below a.
const TIED: ResolverResponse = {
  ...DATA,
  problem_labels: ['A'],
  teams: [team(0), team(1)],
  initial: [
    {
      team: 0,
      score: score(0, 0),
      cells: [{ attempts: 0, solved: false, pending: 1 }],
    },
    { team: 1, score: score(0, 0), cells: [null] },
  ],
  steps: [
    { kind: 'finalize', team: 1, position: 1, rank: 2 },
    {
      kind: 'reveal',
      team: 0,
      problem: 0,
      from: 0,
      to: 0,
      cell: { attempts: 1, solved: true, time: 10, penalty: 10 },
      score: score(1, 10),
    },
    { kind: 'finalize', team: 0, position: 0, rank: 1 },
  ],
};

test('a finalized team shows its final rank, even tied with a pending one', () => {
  const board = createBoard(TIED);
  seek(board, TIED.steps, 1);
  assert.deepEqual(displayRanks(board), [1, 2]);
});

test('a board where nobody solved anything honours nobody', () => {
  const nobody: ResolverResponse = {
    ...TIED,
    initial: TIED.initial.map((row) => ({ ...row, cells: [null] })),
    steps: [
      { kind: 'finalize', team: 1, position: 1, rank: 1 },
      { kind: 'finalize', team: 0, position: 0, rank: 1 },
    ],
  };
  const beats = buildBeats(nobody.steps, finalTally(nobody), {
    medals: { gold: 4, silver: 4, bronze: 4 },
    honourFirstSolves: true,
  });
  assert.ok(beats.every((b) => b.kind !== 'award'));
});

test('saved progress lands on what was shown, whatever the options became', () => {
  const tally = finalTally(DATA);
  const honour = buildBeats(DATA.steps, tally, {
    medals: { gold: 1, silver: 1, bronze: 0 },
    honourFirstSolves: true,
  });
  const plain = buildBeats(DATA.steps, tally, {
    medals: { gold: 0, silver: 0, bronze: 0 },
    honourFirstSolves: false,
  });
  // The award of team 2 (step 3) is gone without the options: rest on its
  // finalize, never past it.
  const award = honour.findIndex((b) => b.kind === 'award' && b.step === 3);
  assert.deepEqual(plain[restingBeat(plain, spotOf(honour, award))], {
    kind: 'finalize',
    step: 3,
  });
  // An armed cell rests before the arm, so the next press opens it again.
  assert.equal(restingBeat(plain, spotOf(plain, 0)), -1);
  assert.equal(restingBeat(plain, spotOf(plain, 1)), 1);
  assert.equal(restingBeat(plain, spotOf(plain, -1)), -1);
  assert.equal(restingBeat(plain, spotOf(plain, plain.length)), plain.length);
});

test('the fingerprint tells two ceremonies apart by their steps', () => {
  const swapped = {
    ...DATA,
    steps: [DATA.steps[1], DATA.steps[0], ...DATA.steps.slice(2)],
  };
  assert.notEqual(boardFingerprint(DATA), boardFingerprint(swapped));
  assert.equal(boardFingerprint(DATA), boardFingerprint({ ...DATA }));
  // The same steps about another team are another ceremony.
  assert.notEqual(
    boardFingerprint(DATA),
    boardFingerprint({ ...DATA, teams: [team(0), team(1), team(7)] }),
  );
});

test('a medal line follows the medals: teams without a solve get none', () => {
  // Team 1 solved nothing, so the silver it would get by place goes unawarded.
  assert.deepEqual(medalLines(TIED, { gold: 1, silver: 1, bronze: 0 }), [
    { tier: 'gold', places: 1 },
  ]);
});

test('a medal line falls below every team tied into the medal', () => {
  const solvedCell = { attempts: 1, solved: true, time: 5, penalty: 5 };
  const tied: ResolverResponse = {
    ...DATA,
    problem_labels: ['A'],
    teams: [team(0), team(1), team(2)],
    initial: [0, 1, 2].map((i) => ({
      team: i,
      score: score(1, 5),
      cells: [solvedCell],
    })),
    steps: [
      { kind: 'finalize', team: 2, position: 2, rank: 2 },
      { kind: 'finalize', team: 1, position: 1, rank: 2 },
      { kind: 'finalize', team: 0, position: 0, rank: 1 },
    ],
  };
  // Two golds, but rank 2 is shared: all three get gold, and the silver
  // goes to nobody.
  assert.deepEqual(medalLines(tied, { gold: 2, silver: 1, bronze: 0 }), [
    { tier: 'gold', places: 3 },
  ]);
});

test('a medal line stands at its count until the reveal shows where it falls', () => {
  const solvedCell = { attempts: 1, solved: true, time: 5, penalty: 5 };
  const tied: ResolverResponse = {
    ...DATA,
    problem_labels: ['A'],
    teams: [team(0), team(1), team(2)],
    initial: [0, 1, 2].map((i) => ({
      team: i,
      score: score(1, 5),
      cells: [solvedCell],
    })),
    steps: [
      { kind: 'finalize', team: 2, position: 2, rank: 2 },
      { kind: 'finalize', team: 1, position: 1, rank: 2 },
      { kind: 'finalize', team: 0, position: 0, rank: 1 },
    ],
  };
  const medals = { gold: 2, silver: 1, bronze: 0 };
  const final = medalLines(tied, medals);
  const board = createBoard(tied);
  // Nobody knows yet that rank 2 is shared: the lines stand at their counts.
  assert.deepEqual(shownMedalLines(final, medals, board), [
    { tier: 'gold', places: 2 },
    { tier: 'silver', places: 3 },
  ]);
  // The third team is finalized with gold: now the line falls below it and
  // the silver nobody won is gone.
  seek(board, tied.steps, 1);
  assert.deepEqual(shownMedalLines(final, medals, board), final);
  seek(board, tied.steps, tied.steps.length);
  assert.deepEqual(shownMedalLines(final, medals, board), final);
});

test('a tier nobody wins goes once the teams that could have won it are shown', () => {
  const medals = { gold: 1, silver: 1, bronze: 1 };
  const final = medalLines(DATA, medals);
  assert.deepEqual(final, [
    { tier: 'gold', places: 1 },
    { tier: 'silver', places: 2 },
  ]);
  const board = createBoard(DATA);
  assert.deepEqual(shownMedalLines(final, medals, board), [
    ...final,
    { tier: 'bronze', places: 3 },
  ]);
  // Team 1 is finalized last, with nothing solved: no bronze line is left,
  // and none is ever drawn below a finalized team.
  seek(board, DATA.steps, 3);
  assert.deepEqual(shownMedalLines(final, medals, board), final);
  for (let applied = 0; applied <= DATA.steps.length; applied++) {
    seek(board, DATA.steps, applied);
    let open = board.order.length;
    while (open > 0 && board.finalRank[board.order[open - 1]] != null) open--;
    for (const line of shownMedalLines(final, medals, board)) {
      const isFinal = final.some(
        (l) => l.tier === line.tier && l.places === line.places,
      );
      assert.ok(isFinal || line.places <= open);
    }
  }
});

test('a show carried to a changed board waits before the team it is on', () => {
  const options = {
    medals: { gold: 1, silver: 0, bronze: 0 },
    honourFirstSolves: false,
  };
  const show = (data: ResolverResponse, opening: number) => ({
    data,
    beats: buildBeats(data.steps, finalTally(data), options),
    opening,
  });
  // t2 is out, and the teams are listed in another order.
  const changed: ResolverResponse = {
    ...DATA,
    teams: [team(1), team(0)],
    initial: [
      { ...DATA.initial[0], team: 1 },
      { ...DATA.initial[1], team: 0 },
    ],
    steps: [
      {
        kind: 'reveal',
        team: 0,
        problem: 1,
        from: 1,
        to: 1,
        cell: { attempts: 1, solved: false },
        score: score(0, 0),
      },
      { kind: 'finalize', team: 0, position: 1, rank: 2 },
      { kind: 'finalize', team: 1, position: 0, rank: 1 },
    ],
  };
  const from = show(DATA, -1);
  const to = show(changed, 0);
  // At the opening it opens the new board at its own.
  assert.equal(carriedBeat(from, -1, to), 0);
  // On t0, it waits before t0's first beat.
  const onT0 = beatOfTeam(from.beats, DATA.steps, 0);
  assert.equal(
    carriedBeat(from, onT0, to),
    beatOfTeam(to.beats, changed.steps, 1) - 1,
  );
  // On t2, who left the board, it opens afresh.
  const onT2 = beatOfTeam(from.beats, DATA.steps, 2);
  assert.equal(carriedBeat(from, onT2, to), 0);
  // At the end it stays there.
  assert.equal(carriedBeat(from, from.beats.length, to), to.beats.length);
});

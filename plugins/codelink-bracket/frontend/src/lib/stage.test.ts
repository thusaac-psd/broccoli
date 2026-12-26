import assert from 'node:assert/strict';
import { test } from 'node:test';

import { makeGame, makeMatch } from './fixtures.test-util.ts';
import {
  firstOpponent,
  gameLabel,
  matchSteps,
  playerStage,
  sideOf,
} from './stage.ts';

const match = makeMatch;

test('sideOf finds the viewer, or null for anyone else', () => {
  const m = match({});
  assert.equal(sideOf(m, 10), 'a');
  assert.equal(sideOf(m, 20), 'b');
  assert.equal(sideOf(m, 30), null);
  assert.equal(sideOf(m, null), null);
});

test("a player's own ranking lands in the OPPONENT's order", () => {
  // A ranked (order_b is set) but B has not (order_a is null).
  const m = match({ order_b: [203, 201, 202] });
  assert.deepEqual(playerStage(m, 'a'), {
    kind: 'waiting_start',
    startsAtMs: null,
  });
  assert.equal(playerStage(m, 'b').kind, 'rank');
});

test('during a game each player is pointed at their own problem', () => {
  const m = match({
    state: 'in_progress',
    order_a: [103, 101, 102],
    order_b: [203, 201, 202],
    current_xiaoju_index: 1,
  });
  assert.deepEqual(playerStage(m, 'a'), {
    kind: 'play',
    game: 1,
    problemId: 101,
  });
  assert.deepEqual(playerStage(m, 'b'), {
    kind: 'play',
    game: 1,
    problemId: 201,
  });
});

test('a tiebreak points both players at the shared problem', () => {
  const m = match({
    state: 'tiebreak',
    current_xiaoju_index: 3,
    tiebreak_problem: 301,
  });
  assert.deepEqual(playerStage(m, 'a'), {
    kind: 'play',
    game: 3,
    problemId: 301,
  });
  assert.deepEqual(playerStage(m, 'b'), {
    kind: 'play',
    game: 3,
    problemId: 301,
  });
});

test('a decided match tells each side whether they advanced', () => {
  const m = match({ state: 'decided', winner: 20 });
  assert.equal(playerStage(m, 'a').kind, 'eliminated');
  assert.equal(playerStage(m, 'b').kind, 'advanced');
});

test('waiting on the judge is its own stage, not "play"', () => {
  const m = match({ state: 'awaiting_judge', current_xiaoju_index: 0 });
  assert.equal(playerStage(m, 'a').kind, 'judging');
});

test('the stepper marks exactly one current step while a game runs', () => {
  const game = (index: number, decided: boolean) =>
    makeGame({ index, decided });
  const m = match({
    state: 'in_progress',
    order_a: [103, 101, 102],
    order_b: [203, 201, 202],
    current_xiaoju_index: 1,
    games: [game(0, true), game(1, false)],
  });
  const steps = matchSteps(m, 'a');
  assert.deepEqual(
    steps.map((s) => s.status),
    ['done', 'done', 'done', 'current', 'upcoming', 'upcoming'],
  );
  assert.equal(
    steps.some((s) => s.key === 'tiebreak'),
    false,
  );
});

test('the tiebreak step appears only once a tiebreak has opened', () => {
  const m = match({
    state: 'tiebreak',
    current_xiaoju_index: 3,
    tiebreak_problem: 301,
  });
  const keys = matchSteps(m, 'a').map((s) => s.key);
  assert.deepEqual(keys, [
    'rank',
    'start',
    'game',
    'game',
    'game',
    'tiebreak',
    'result',
  ]);
});

test('once both have ranked, the waiting player learns when the match starts', () => {
  const m = match({
    order_a: [103, 101, 102],
    order_b: [203, 201, 202],
    starts_at_ms: 90_000,
  });
  assert.deepEqual(playerStage(m, 'a'), {
    kind: 'waiting_start',
    startsAtMs: 90_000,
  });
});

test('five-game stages show game five before tiebreak one', () => {
  const m = makeMatch({ group_a: [1, 2, 3, 4, 5], group_b: [6, 7, 8, 9, 10] });
  assert.equal(matchSteps(m, 'a').filter((s) => s.key === 'game').length, 5);
  assert.deepEqual(gameLabel(m, 4), [
    'codelink-bracket.game.regular',
    { n: 5 },
  ]);
  assert.deepEqual(gameLabel(m, 5), [
    'codelink-bracket.game.tiebreak',
    { n: 1 },
  ]);
  assert.deepEqual(gameLabel(m, 6, true), [
    'codelink-bracket.game.shortTiebreak',
    { n: 2 },
  ]);
});

test('a two-zero FT win shows only the played games and the final result', () => {
  const m = match({
    state: 'decided',
    winner: 10,
    score_a: 2,
    games: [0, 1].map((index) =>
      makeGame({ index, winner: 10, decided: true }),
    ),
  });
  const steps = matchSteps(m, 'a');
  assert.deepEqual(
    steps.map((s) => s.key),
    ['rank', 'start', 'game', 'game', 'result'],
  );
  assert.ok(steps.every((s) => s.status === 'done'));
});

test('neighbouring seeds meet in the first stage', () => {
  const seeds = [7, 8, 9, 10].map((user_id) => ({ user_id, name: null }));
  assert.equal(firstOpponent(seeds, 7)?.user_id, 8);
  assert.equal(firstOpponent(seeds, 10)?.user_id, 9);
  assert.equal(firstOpponent(seeds, 11), null);
  assert.equal(firstOpponent(seeds, undefined), null);
});

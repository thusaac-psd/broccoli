import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { GameView } from '../types.ts';
import { makeGame, makeMatch } from './fixtures.test-util.ts';
import {
  type GameEnded,
  gameNotificationText,
  gameUpdates,
  notificationPath,
} from './notifications.ts';

/** The settled games among what `gameUpdates` tells. */
const ended = (update: ReturnType<typeof gameUpdates>): GameEnded[] =>
  update.notifications.filter((n) => n.kind === 'ended');

const echoT = (key: string, params?: Record<string, string | number>) =>
  `${key}:${JSON.stringify(params)}`;

function game(index: number, winner: number | null, decided = true): GameView {
  return makeGame({
    index,
    winner,
    decided,
    tiebreak: index >= 3,
    opened_at_ms: 1000 + index,
    deadline_ms: 2000 + index,
    problem_a: 101,
    problem_b: 201,
  });
}

test('first snapshot establishes a baseline without replaying history', () => {
  const matches = [makeMatch({ state: 'intermission', games: [game(0, 10)] })];
  const first = gameUpdates(matches, 10, null);
  assert.deepEqual(first.notifications, []);
  assert.equal(first.seen.length, 1);
  assert.deepEqual(gameUpdates(matches, 10, first.seen).notifications, []);
});

test('each small game notifies both players before the whole match ends', () => {
  const matches = [
    makeMatch({
      state: 'in_progress',
      games: [game(0, 10), game(1, null, false)],
    }),
  ];
  const own = ended(gameUpdates(matches, 10, []));
  const opponent = ended(gameUpdates(matches, 20, []));
  assert.equal(own.length, 1);
  assert.equal(own[0].result, 'won');
  assert.deepEqual(own[0].score, [1, 0]);
  assert.equal(opponent[0].result, 'lost');
  assert.deepEqual(opponent[0].score, [0, 1]);
  assert.deepEqual(gameUpdates(matches, 30, []).notifications, []);
});

test('deadlines and match-level staff decisions do not fabricate small-game results', () => {
  for (const state of [
    'in_progress',
    'awaiting_judge',
    'needs_adjudication',
    'decided',
  ] as const) {
    const match = makeMatch({ state, games: [game(0, null, false)] });
    assert.deepEqual(ended(gameUpdates([match], 10, [])), []);
  }
});

test('reconnection catches every missed game and the previous round final result', () => {
  const previous = makeMatch({
    state: 'decided',
    games: [game(0, 10), game(1, null), game(2, 20)],
  });
  const next = makeMatch({
    id: 8,
    round: 2,
    state: 'intermission',
    games: [game(0, 10)],
  });
  const update = gameUpdates([next, previous], 10, []);
  assert.deepEqual(
    ended(update).map((n) => n.result),
    ['won', 'timeout', 'lost', 'won'],
  );
  assert.deepEqual(
    ended(update).map((n) => n.score),
    [
      [1, 0],
      [1, 0],
      [1, 1],
      [1, 0],
    ],
  );
  const restored = JSON.parse(JSON.stringify(update.seen)) as string[];
  assert.deepEqual(
    gameUpdates([previous, next], 10, restored).notifications,
    [],
  );
});

test('tiebreak numbering follows the configured game count and final games still notify', () => {
  const match = makeMatch({
    state: 'decided',
    group_a: [1, 2, 3, 4, 5],
    games: [game(5, 20)],
  });
  const [notice] = ended(gameUpdates([match], 10, []));
  assert.deepEqual(notice.label, ['codelink-bracket.game.tiebreak', { n: 1 }]);
  assert.match(
    gameNotificationText(notice, echoT, 'en').body,
    /notifications.lost/,
  );
});

test('a new game opening distinguishes reused bracket ids after a setup reset', () => {
  const old = makeMatch({ state: 'intermission', games: [game(0, 10)] });
  const baseline = gameUpdates([old], 10, null).seen;
  const restarted = makeMatch({
    state: 'intermission',
    games: [{ ...game(0, 20), opened_at_ms: 10_000 }],
  });
  assert.equal(gameUpdates([restarted], 10, baseline).notifications.length, 1);
});

test('the ranking opening is told once, to a player who has yet to rank', () => {
  const none = gameUpdates([], 10, null).seen;
  const open = makeMatch({ id: 4, ordering_deadline_ms: 180_000 });
  const first = gameUpdates([open], 10, none);
  assert.deepEqual(first.notifications, [
    {
      kind: 'ranking',
      key: 'ranking:4:180000',
      matchId: 4,
      opponent: 'bob',
      deadlineMs: 180_000,
    },
  ]);
  assert.deepEqual(gameUpdates([open], 10, first.seen).notifications, []);
  assert.equal(notificationPath(1, first.notifications[0]), '/contests/1');
  // Player A's ranking is the order player B follows.
  const ranked = { ...open, order_b: [201, 202, 203] };
  assert.deepEqual(gameUpdates([ranked], 10, none).notifications, []);
  assert.equal(gameUpdates([ranked], 20, none).notifications.length, 1);
});

test('a game starting leads to its problem, unless it is over by the time it is heard', () => {
  const playing = makeMatch({
    id: 4,
    state: 'in_progress',
    order_a: [103, 101, 102],
    current_xiaoju_index: 1,
    games: [game(0, 10), game(1, null, false)],
  });
  const update = gameUpdates([playing], 10, []);
  assert.deepEqual(
    update.notifications.map((n) => n.kind),
    ['ended', 'started'],
  );
  assert.equal(
    notificationPath(1, update.notifications[1]),
    '/contests/1/problems/101',
  );
  const over = {
    ...playing,
    state: 'intermission' as const,
    games: [game(0, 10), game(1, 20)],
  };
  assert.deepEqual(
    gameUpdates([over], 10, []).notifications.map((n) => n.kind),
    ['ended', 'ended'],
  );
});

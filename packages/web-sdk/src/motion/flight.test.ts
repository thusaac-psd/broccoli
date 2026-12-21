import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  FLIGHT_MAX_MS,
  FLIGHT_MIN_MS,
  flightMs,
  FRAME_RATE,
  MAX_FRAME_ROWS,
  plan,
  STEP_MS,
  timeAt,
  wayAt,
} from './flight.ts';

test('a move takes longer the further it goes, within its bounds', () => {
  assert.equal(flightMs(0), 0);
  assert.equal(flightMs(1), FLIGHT_MIN_MS);
  assert.equal(flightMs(-1), FLIGHT_MIN_MS);
  let previous = 0;
  for (const places of [1, 2, 4, 8, 12]) {
    assert.ok(flightMs(places) > previous, `${places} places`);
    previous = flightMs(places);
  }
  assert.equal(flightMs(30), FLIGHT_MAX_MS);
});

test('no frame of a move, however far, carries the board further than the eye follows', () => {
  for (const places of [1, 2, 5, 12, 30, 31, 60, 148, 199, 500]) {
    const ms = flightMs(places);
    const frames = Math.ceil((ms * FRAME_RATE) / 1000);
    let worst = 0;
    for (let f = 1; f <= frames; f += 1) {
      const step =
        (wayAt(Math.min(1, (f * 1000) / FRAME_RATE / ms)) -
          wayAt(((f - 1) * 1000) / FRAME_RATE / ms)) *
        places;
      worst = Math.max(worst, step);
    }
    assert.ok(
      worst <= MAX_FRAME_ROWS,
      `${places} places: ${worst} rows a frame`,
    );
  }
});

test('a hurried show moves faster, but never past half a row a frame', () => {
  assert.equal(flightMs(1, 2), FLIGHT_MIN_MS / 2);
  for (const speed of [2, 4]) {
    for (const places of [1, 4, 30, 148]) {
      const ms = flightMs(places, speed);
      assert.ok(ms <= flightMs(places), `${places} places at ${speed}x`);
      const frames = Math.ceil((ms * FRAME_RATE) / 1000);
      let worst = 0;
      for (let f = 1; f <= frames; f += 1) {
        const step =
          (wayAt(Math.min(1, (f * 1000) / FRAME_RATE / ms)) -
            wayAt(((f - 1) * 1000) / FRAME_RATE / ms)) *
          places;
        worst = Math.max(worst, step);
      }
      assert.ok(worst <= MAX_FRAME_ROWS + 1e-9, `${places} at ${speed}x`);
    }
  }
});

test('the eased row reaches halfway at half time and its ends at its ends', () => {
  assert.ok(Math.abs(timeAt(0.5) - 0.5) < 1e-6);
  assert.ok(timeAt(0) < 1e-6);
  assert.ok(timeAt(1) > 1 - 1e-6);
  // Slow out: the first tenth of the way takes more than a tenth of the time.
  assert.ok(timeAt(0.1) > 0.1);
});

test('a climb flies, and each row it passes steps down as the climber reaches it', () => {
  // Team 9 climbs from fifth to first; the four above step down one.
  const before = new Map([
    [1, 0],
    [2, 1],
    [3, 2],
    [4, 3],
    [9, 4],
    [5, 5],
  ]);
  const moves = plan(before, [9, 1, 2, 3, 4, 5]);
  const flier = moves.find((m) => m.id === 9)!;
  assert.equal(flier.flies, true);
  assert.equal(flier.ms, flightMs(4));
  const passed = [4, 3, 2, 1].map((id) => moves.find((m) => m.id === id)!);
  passed.forEach((move) => assert.equal(move.ms, STEP_MS));
  // Nearest first.
  for (let i = 1; i < passed.length; i++) {
    assert.ok(passed[i]!.delayMs > passed[i - 1]!.delayMs);
  }
  assert.ok(passed[3]!.delayMs + STEP_MS <= flier.ms + STEP_MS);
  assert.equal(
    moves.some((m) => m.id === 5),
    false,
    'a row that keeps its place does not move',
  );
});

test('a swap of two neighbours moves both at once, neither lifted', () => {
  const moves = plan(
    new Map([
      [1, 0],
      [2, 1],
    ]),
    [2, 1],
  );
  assert.equal(moves.length, 2);
  assert.ok(
    moves.every((m) => !m.flies && m.delayMs === 0 && m.ms === FLIGHT_MIN_MS),
  );
});

test('the easing CSS reads is the curve the rows are timed by', async () => {
  const { FLIGHT_EASE, FLIGHT_EASING } = await import('./flight.ts');
  assert.equal(FLIGHT_EASING, `cubic-bezier(${FLIGHT_EASE.join(', ')})`);
});

test('a row whose whole move is out of view is left still', () => {
  // Team 40 climbs into a window of places 0 to 12; the rows it passes
  // below place 13 each drop one place, all out of view.
  const order = Array.from({ length: 50 }, (_, i) => i);
  const before = new Map(order.map((id) => [id, id]));
  const after = [
    ...order.slice(0, 4),
    39,
    ...order.slice(4, 39),
    ...order.slice(40),
  ];
  const moves = plan(before, after, [0, 13]);
  const ids = moves.map((m) => m.id).sort((a, b) => a - b);
  // The climber, and the rows from place 4 to 12 that drop, the last of
  // them out past the edge.
  assert.deepEqual(ids, [4, 5, 6, 7, 8, 9, 10, 11, 12, 39]);
  const climber = moves.find((m) => m.id === 39)!;
  // From two places past the edge: its glow, under a place deep, starts
  // out of view with it.
  assert.equal(climber.shownFrom, 14);
  assert.equal(climber.shownTo, 4);
});

test('a row whose whole move is out of view glows nowhere in it', () => {
  // Team 50 climbs to place 44 while the window shows places 0 to 12.
  const order = Array.from({ length: 60 }, (_, i) => i);
  const before = new Map(order.map((id) => [id, id]));
  const after = [
    ...order.slice(0, 44),
    50,
    ...order.slice(44, 50),
    ...order.slice(51),
  ];
  const moves = plan(before, after, [0, 13]);
  for (const move of moves) {
    assert.ok(move.shownFrom >= 14 && move.shownTo >= 14, String(move.id));
  }
});

test('the way covered and the time taken are inverses', async () => {
  const { wayAt } = await import('./flight.ts');
  for (const share of [0, 0.1, 0.25, 0.5, 0.8, 1]) {
    assert.ok(Math.abs(wayAt(timeAt(share)) - share) < 1e-6, String(share));
  }
});

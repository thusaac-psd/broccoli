import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  ErrorBeacons,
  errorKey,
  KEPT,
  PAGE_LIMIT,
  PAGE_WINDOW_MS,
  RESEND_AFTER_MS,
} from './error-beacons.ts';

const SCRIPT_ERROR = errorKey('Script error.', undefined);

test('an error in a loop is sent once a minute, with its repeats', () => {
  const beacons = new ErrorBeacons();
  assert.equal(beacons.take(SCRIPT_ERROR, 0), 0);
  // Six a second for the rest of the minute: none of them goes out.
  let sent = 0;
  for (let t = 1; t < RESEND_AFTER_MS; t += 166) {
    if (beacons.take(SCRIPT_ERROR, t) !== null) sent += 1;
  }
  assert.equal(sent, 0);
  assert.equal(beacons.take(SCRIPT_ERROR, RESEND_AFTER_MS), 362);
  assert.equal(beacons.take(SCRIPT_ERROR, RESEND_AFTER_MS + 1), null);
});

test('an hour of a loop sends at most one report a minute', () => {
  const beacons = new ErrorBeacons();
  let sent = 0;
  let repeats = 0;
  for (let t = 0; t < 60 * 60_000; t += 170) {
    const r = beacons.take(SCRIPT_ERROR, t);
    if (r !== null) {
      sent += 1;
      repeats += r;
    }
  }
  assert.equal(sent, 60);
  // Every occurrence is accounted for, sent or counted, but the last
  // minute's that are still waiting.
  assert.ok(repeats > 20_000);
});

test('different errors are each sent, up to the page limit a minute', () => {
  const beacons = new ErrorBeacons();
  for (let i = 0; i < PAGE_LIMIT; i += 1) {
    assert.equal(beacons.take(errorKey(`e${i}`, 'a.js:1:1'), i), 0);
  }
  assert.equal(
    beacons.take(errorKey('one more', 'a.js:1:1'), PAGE_LIMIT),
    null,
  );
  assert.equal(
    beacons.take(errorKey('one more', 'a.js:1:1'), PAGE_WINDOW_MS),
    0,
  );
});

test('the same message from another place is another error', () => {
  const beacons = new ErrorBeacons();
  assert.equal(beacons.take(errorKey('x', 'a.js:1:1'), 0), 0);
  assert.equal(beacons.take(errorKey('x', 'b.js:1:1'), 0), 0);
});

test('a page remembers a bounded number of errors', () => {
  const beacons = new ErrorBeacons();
  const first = errorKey('first', undefined);
  beacons.take(first, 0);
  beacons.take(first, 1);
  beacons.take(first, 2);
  // Spread over windows so the page limit never applies.
  for (let i = 1; i <= KEPT; i += 1) {
    beacons.take(errorKey(`e${i}`, undefined), i * PAGE_WINDOW_MS);
  }
  // Forgotten with its two repeats: it goes out as new.
  assert.equal(beacons.take(first, (KEPT + 1) * PAGE_WINDOW_MS), 0);
});

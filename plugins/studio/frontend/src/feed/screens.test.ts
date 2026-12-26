import assert from 'node:assert/strict';
import { test } from 'node:test';

import { screensAllowed } from './screens.ts';

const HOLD = 4 * 3600;
const current = (agoMs: number) => ({ agoMs, current: true });

test('a current board that holds nothing back allows screens before the freeze', () => {
  assert.equal(
    screensAllowed('open', false, current(1_000), 3_600_000, HOLD),
    true,
  );
  assert.equal(
    screensAllowed('open', false, current(1_000), 3_600_000, null),
    true,
  );
});

test('a board that holds results back, or none at all, plays webcams', () => {
  assert.equal(
    screensAllowed('open', true, current(0), 3_600_000, HOLD),
    false,
  );
  assert.equal(screensAllowed('open', null, null, 3_600_000, HOLD), false);
  assert.equal(screensAllowed('open', false, null, 3_600_000, HOLD), false);
});

test('results the contest hides keep screens off, though its board holds nothing back', () => {
  for (const results of ['held', 'unknown', null] as const) {
    assert.equal(
      screensAllowed(results, false, current(1_000), 3_600_000, null),
      false,
    );
  }
});

test('a board read that is not current plays webcams', () => {
  assert.equal(
    screensAllowed(
      'open',
      false,
      { agoMs: 1_000, current: false },
      3_600_000,
      HOLD,
    ),
    false,
  );
});

test('a board read before the freeze plays webcams once the clock is inside it', () => {
  const inside = HOLD * 1000 + 3_000;
  assert.equal(
    screensAllowed('open', false, current(10_000), inside, HOLD),
    false,
  );
  // A read since the freeze began speaks for it: results are published.
  assert.equal(
    screensAllowed('open', false, current(2_000), inside, HOLD),
    true,
  );
});

import assert from 'node:assert/strict';
import { test } from 'node:test';

import { nextSameWeekday } from './copy-contest.ts';

const start = new Date(2026, 2, 7, 9, 30);
const at = (month: number, day: number, hour: number) =>
  new Date(2026, month, day, hour).getTime();

test('a contest yet to run is copied to the week after it', () => {
  assert.deepEqual(
    nextSameWeekday(start, at(1, 1, 0)),
    new Date(2026, 2, 14, 9, 30),
  );
});

test('one that ran is copied to the next such weekday, at its local time', () => {
  assert.deepEqual(
    nextSameWeekday(start, at(6, 1, 0)),
    new Date(2026, 6, 4, 9, 30),
  );
  assert.deepEqual(
    nextSameWeekday(start, at(6, 4, 10)),
    new Date(2026, 6, 11, 9, 30),
  );
});

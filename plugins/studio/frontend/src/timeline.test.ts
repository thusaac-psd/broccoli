import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { FeedRun } from './feed/types.ts';
import { freezeAt, MARK_WIDTH, timelineMarks } from './timeline.ts';

const run = (id: number, seconds: number, fields: Partial<FeedRun> = {}) =>
  ({
    id,
    user_id: 1,
    username: 't',
    display_name: 'T',
    problem_id: 1,
    label: 'A',
    contest_seconds: seconds,
    status: 'judged',
    accepted: false,
    verdict: 'WrongAnswer',
    submitted_at_ms: 0,
    ...fields,
  }) satisfies FeedRun;

test('marks sit along the contest, oldest first, inside the strip', () => {
  const marks = timelineMarks(
    [run(3, 18_000), run(1, 0), run(2, 9_000, { accepted: true })],
    false,
    18_000,
    106,
  );
  assert.deepEqual(
    marks.map((m) => [m.id, m.x, m.kind]),
    [
      [1, 0, 'no'],
      [2, 50, 'ok'],
      [3, 100, 'no'],
    ],
  );
  assert.ok(marks.every((m) => m.x + MARK_WIDTH <= 106));
});

test('a held run is a held mark at its submit time, and nothing more', () => {
  const [mark] = timelineMarks(
    [
      run(1, 16_000, {
        status: 'pending',
        accepted: undefined,
        verdict: undefined,
      }),
    ],
    true,
    18_000,
  );
  assert.equal(mark!.kind, 'wait');
});

test('a run past either end sits at that end', () => {
  const marks = timelineMarks(
    [run(1, -60), run(2, 99_999)],
    false,
    18_000,
    106,
  );
  assert.deepEqual(
    marks.map((m) => m.x),
    [0, 100],
  );
});

test('the freeze starts where the board holds results from', () => {
  assert.equal(freezeAt(14_400, 18_000, 450), 360);
  assert.equal(freezeAt(undefined, 18_000, 450), null);
});

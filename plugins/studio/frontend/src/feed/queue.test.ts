import assert from 'node:assert/strict';
import { test } from 'node:test';

import { onScreen, QUEUE } from './queue.ts';
import type { FeedRun, RunFeed } from './types.ts';

const S = 1000;

let next = 1;
/** A rejected run submitted at `at` and judged two seconds later. */
function run(at: number, fields: Partial<FeedRun> = {}): FeedRun {
  const id = fields.id ?? next++;
  return {
    id,
    user_id: fields.user_id ?? id,
    username: `t${id}`,
    display_name: `Team ${id}`,
    problem_id: 1,
    label: 'A',
    contest_seconds: Math.floor(at / S),
    status: 'judged',
    accepted: false,
    verdict: 'WA',
    submitted_at_ms: at,
    judged_at_ms: at + 2 * S,
    ...fields,
  };
}
const accepted = (at: number, fields: Partial<FeedRun> = {}) =>
  run(at, { accepted: true, verdict: 'AC', ...fields });
const pending = (at: number, fields: Partial<FeedRun> = {}) =>
  run(at, {
    status: 'pending',
    accepted: undefined,
    verdict: undefined,
    judged_at_ms: undefined,
    ...fields,
  });
const feed = (runs: FeedRun[], held_back = false): RunFeed => ({
  held_back,
  runs: [...runs].reverse(),
});
const ids = (f: RunFeed, now: number, pinned: number | null = null) =>
  onScreen(f, now, pinned)
    .map((e) => e.run.id)
    .sort((a, b) => a - b);

test('two pages reading the same feeds draw the same rows, whenever they opened', () => {
  const all: FeedRun[] = [];
  const reads: { feed: RunFeed; at: number }[] = [];
  for (let i = 0; i < 60; i++) {
    const at = i * 3 * S;
    const kind = i % 7;
    all.push(
      kind === 0
        ? accepted(at, { first_solve: i % 14 === 0 })
        : kind === 1
          ? pending(at)
          : run(at),
    );
    reads.push({ feed: feed(all), at: at + S });
  }
  // One page has read every feed since the start; another opens late.
  const early = reads.map((r) => ids(r.feed, r.at));
  const late = reads.slice(40).map((r) => ids(r.feed, r.at));
  assert.deepEqual(late, early.slice(40));
  assert.ok(early[early.length - 1]!.length > 0);
});

test('an accepted run stays its full minute behind a burst of rejects', () => {
  const all = Array.from({ length: 8 }, (_, i) => run(i * S));
  const ac = accepted(61 * S);
  all.push(ac);
  const acShows = ac.judged_at_ms!;
  // Twelve rejects in the next 30 s, one every 2.5 s.
  for (let i = 0; i < 12; i++) all.push(run(acShows + (i + 1) * 2500));
  const later = acShows + 12 * 2500 + 3 * S;
  assert.ok(ids(feed(all), later).includes(ac.id));
  assert.equal(onScreen(feed(all), later, null).length, QUEUE.rows);
  // Its minute over, it leaves.
  assert.ok(!ids(feed(all), acShows + QUEUE.judgedMs).includes(ac.id));
});

test('a first solve stays two minutes and is never pushed off by full rows', () => {
  const first = accepted(0, { first_solve: true, judged_at_ms: 0 });
  const all = [first];
  for (let i = 0; i < 40; i++) {
    all.push((i % 3 === 0 ? accepted : run)((i + 1) * 2 * S));
  }
  assert.ok(ids(feed(all), 90 * S).includes(first.id));
  assert.ok(ids(feed(all), QUEUE.firstMs - 1).includes(first.id));
  assert.ok(!ids(feed(all), QUEUE.firstMs).includes(first.id));
});

test('full rows push off a reject before an accepted run, oldest first, for good', () => {
  const at = (i: number) => ({ judged_at_ms: i * S });
  const goods = Array.from({ length: 4 }, (_, i) => accepted(i * S, at(i)));
  const bads = Array.from({ length: 4 }, (_, i) => run((4 + i) * S, at(4 + i)));
  const late = run(8 * S, at(8));
  const all = feed([...goods, ...bads, late]);
  const shown = [...goods, ...bads.slice(1), late].map((r) => r.id);
  assert.deepEqual(ids(all, 9 * S), shown);
  // The reject pushed off does not come back once others leave.
  const gone = bads[0]!.id;
  const quieter = feed([...goods, ...bads, late, run(20 * S, at(20))]);
  assert.ok(!ids(quieter, 21 * S).includes(gone));
});

test('runs being judged are capped, and one waiting shows once judged', () => {
  const runs = Array.from({ length: QUEUE.judging + 2 }, (_, i) =>
    pending(i * S),
  );
  assert.equal(onScreen(feed(runs), 10 * S, null).length, QUEUE.judging);
  const waiting = runs[runs.length - 1]!;
  assert.ok(!ids(feed(runs), 10 * S).includes(waiting.id));
  const judged = runs.map((r) =>
    r.id === waiting.id
      ? accepted(r.submitted_at_ms, { id: r.id, judged_at_ms: 11 * S })
      : r,
  );
  const now = onScreen(feed(judged), 12 * S, null);
  assert.equal(now.find((e) => e.run.id === waiting.id)?.kind, 'good');
});

test('a run being judged stays at most five minutes, then its verdict starts a new stay', () => {
  const slow = pending(0);
  assert.ok(!ids(feed([slow]), QUEUE.judgingMs).includes(slow.id));
  const done = run(0, {
    id: slow.id,
    verdict: 'TLE',
    judged_at_ms: QUEUE.judgingMs + S,
  });
  assert.ok(ids(feed([done]), QUEUE.judgingMs + 2 * S).includes(done.id));
});

test("a frozen board shows a held-back run as made, for a judged run's stay", () => {
  const held = pending(0);
  assert.equal(onScreen(feed([held], true), 0, null)[0]!.kind, 'judged');
  assert.deepEqual(ids(feed([held], true), QUEUE.judgedMs), []);
});

test('a pinned run stays past its time and is never pushed off', () => {
  const pin = run(0);
  const all = [pin];
  for (let i = 0; i < 30; i++) all.push(accepted((i + 1) * 20 * S));
  const now = 31 * 20 * S;
  assert.ok(ids(feed(all), now, pin.id).includes(pin.id));
  assert.ok(!ids(feed(all), now).includes(pin.id));
});

test('a pinned run keeps its row when every other row is a first solve newer than it', () => {
  const pin = run(0);
  const all = [pin];
  for (let i = 0; i < QUEUE.rows; i++) {
    all.push(accepted((100 + i) * S, { first_solve: true }));
  }
  const shown = ids(feed(all), 110 * S, pin.id);
  assert.equal(shown.length, QUEUE.rows);
  assert.ok(shown.includes(pin.id));
  // The oldest of the others gives up its row.
  assert.ok(!shown.includes(all[1]!.id));
});

test('a pinned run already gone from the ticker comes back while in the feed', () => {
  const old = run(0);
  assert.deepEqual(ids(feed([old]), 2 * S + QUEUE.judgedMs), []);
  assert.deepEqual(ids(feed([old]), 2 * S + QUEUE.judgedMs, old.id), [old.id]);
  // Off the feed, the pin shows nothing.
  assert.deepEqual(ids(feed([]), 2 * S + QUEUE.judgedMs, old.id), []);
});

test('without a verdict of accepted, a raised best score is a good run', () => {
  const score = (at: number, s: number) =>
    run(at, { user_id: 9, accepted: undefined, verdict: undefined, score: s });
  const a = score(0, 30);
  const b = score(S, 30);
  const c = score(2 * S, 70);
  const kinds = Object.fromEntries(
    onScreen(feed([a, b, c]), 5 * S, null).map((e) => [e.run.id, e.kind]),
  );
  assert.equal(kinds[a.id], 'good');
  assert.equal(kinds[b.id], 'judged');
  assert.equal(kinds[c.id], 'good');
});

test('a run shows as judging until its judged time, then as its result', () => {
  const r = accepted(0, { judged_at_ms: 30 * S });
  assert.equal(onScreen(feed([r]), 10 * S, null)[0]!.kind, 'judging');
  assert.equal(onScreen(feed([r]), 30 * S, null)[0]!.kind, 'good');
  assert.ok(ids(feed([r]), 30 * S + QUEUE.judgedMs - 1).includes(r.id));
});

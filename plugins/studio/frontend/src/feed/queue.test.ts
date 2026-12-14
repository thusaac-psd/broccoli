import assert from 'node:assert/strict';
import { test } from 'node:test';

import { advance, emptyQueue, onScreen, QUEUE, type Queue } from './queue.ts';
import type { FeedRun, RunFeed } from './types.ts';

const S = 1000;

let next = 1;
function run(fields: Partial<FeedRun> = {}): FeedRun {
  const id = fields.id ?? next++;
  return {
    id,
    user_id: fields.user_id ?? id,
    username: `t${id}`,
    display_name: `Team ${id}`,
    problem_id: 1,
    label: 'A',
    contest_seconds: id * 10,
    status: 'judged',
    accepted: false,
    verdict: 'WA',
    ...fields,
  };
}
const feed = (runs: FeedRun[], held_back = false): RunFeed => ({
  held_back,
  runs: [...runs].reverse(),
});
const ids = (q: Queue) =>
  onScreen(q)
    .map((e) => e.run.id)
    .sort((a, b) => a - b);

/** A contest at pace: `runs` reads, one per `every` ms from `from`. */
function play(q: Queue, reads: RunFeed[], from: number, every: number) {
  let at = from;
  for (const f of reads) {
    q = advance(q, f, at, null);
    at += every;
  }
  return q;
}

test('the first read shows the latest runs without treating them as news', () => {
  const runs = Array.from({ length: 20 }, () => run());
  const q = advance(emptyQueue(), feed(runs), 0, null);
  assert.deepEqual(
    ids(q),
    runs.slice(-QUEUE.rows).map((r) => r.id),
  );
});

test('an accepted run stays its full minute behind a burst of rejects', () => {
  const seed = Array.from({ length: 8 }, () => run());
  let q = advance(emptyQueue(), feed(seed), 0, null);
  const ac = run({ accepted: true, verdict: 'AC' });
  const all = [...seed, ac];
  q = advance(q, feed(all), 61 * S, null);
  // Twelve rejects in the next 30 s, one every 2.5 s.
  for (let i = 0; i < 12; i++) {
    all.push(run());
    q = advance(q, feed(all), 61 * S + (i + 1) * 2500, null);
  }
  assert.ok(ids(q).includes(ac.id), 'the accepted run is still on screen');
  assert.equal(onScreen(q).length, QUEUE.rows);
  // Its minute over, it leaves.
  q = advance(q, feed(all), 61 * S + QUEUE.judgedMs, null);
  assert.ok(!ids(q).includes(ac.id));
});

test('a first solve stays two minutes and is never pushed off by full rows', () => {
  let q = advance(emptyQueue(), feed([]), 0, null);
  const first = run({ accepted: true, verdict: 'AC', first_solve: true });
  const all = [first];
  q = advance(q, feed(all), 0, null);
  for (let i = 0; i < 40; i++) {
    all.push(
      run({ accepted: i % 3 === 0, verdict: i % 3 === 0 ? 'AC' : 'WA' }),
    );
    q = advance(q, feed(all), (i + 1) * 2 * S, null);
  }
  assert.ok(ids(q).includes(first.id));
  q = advance(q, feed(all), QUEUE.firstMs - 1, null);
  assert.ok(ids(q).includes(first.id));
  q = advance(q, feed(all), QUEUE.firstMs, null);
  assert.ok(!ids(q).includes(first.id));
});

test('full rows push off a reject before an accepted run, oldest first', () => {
  let q = advance(emptyQueue(), feed([]), 0, null);
  const all: FeedRun[] = [];
  const goods = Array.from({ length: 4 }, () =>
    run({ accepted: true, verdict: 'AC' }),
  );
  const bads = Array.from({ length: 4 }, () => run());
  for (const r of [...goods, ...bads]) {
    all.push(r);
    q = advance(q, feed(all), 0, null);
  }
  const late = run();
  all.push(late);
  q = advance(q, feed(all), S, null);
  assert.deepEqual(
    ids(q),
    [...goods, ...bads.slice(1), late].map((r) => r.id),
  );
});

test('runs being judged are capped, and one waiting shows once judged', () => {
  let q = advance(emptyQueue(), feed([]), 0, null);
  const pending = Array.from({ length: QUEUE.judging + 2 }, () =>
    run({ status: 'pending', accepted: undefined, verdict: undefined }),
  );
  q = advance(q, feed(pending), S, null);
  assert.equal(onScreen(q).length, QUEUE.judging);
  const waiting = pending[pending.length - 1]!;
  assert.ok(!ids(q).includes(waiting.id));
  const judged = pending.map((r) =>
    r.id === waiting.id
      ? { ...r, status: 'judged' as const, accepted: true, verdict: 'AC' }
      : r,
  );
  q = advance(q, feed(judged), 2 * S, null);
  assert.ok(ids(q).includes(waiting.id));
  assert.equal(onScreen(q).find((e) => e.run.id === waiting.id)!.kind, 'good');
});

test('a run being judged stays at most five minutes, then its verdict starts a new stay', () => {
  let q = advance(emptyQueue(), feed([]), 0, null);
  const slow = run({
    status: 'pending',
    accepted: undefined,
    verdict: undefined,
  });
  q = advance(q, feed([slow]), 0, null);
  q = advance(q, feed([slow]), QUEUE.judgingMs, null);
  assert.ok(!ids(q).includes(slow.id));
  const done = {
    ...slow,
    status: 'judged' as const,
    accepted: false,
    verdict: 'TLE',
  };
  q = advance(q, feed([done]), QUEUE.judgingMs + S, null);
  assert.ok(ids(q).includes(done.id));
});

test("a frozen board shows a held-back run as made, for a judged run's stay", () => {
  let q = advance(emptyQueue(), feed([], true), 0, null);
  const held = run({
    status: 'pending',
    accepted: undefined,
    verdict: undefined,
  });
  q = advance(q, feed([held], true), 0, null);
  assert.equal(onScreen(q)[0]!.kind, 'judged');
  q = advance(q, feed([held], true), QUEUE.judgedMs, null);
  assert.deepEqual(ids(q), []);
});

test('a pinned run stays past its time and is never pushed off', () => {
  let q = advance(emptyQueue(), feed([]), 0, null);
  const pin = run();
  const all = [pin];
  q = advance(q, feed(all), 0, pin.id);
  for (let i = 0; i < 30; i++) {
    all.push(run({ accepted: true, verdict: 'AC' }));
    q = advance(q, feed(all), (i + 1) * 20 * S, pin.id);
  }
  assert.ok(ids(q).includes(pin.id));
  // Unpinned, it leaves at the next read.
  q = advance(q, feed(all), 31 * 20 * S, null);
  assert.ok(!ids(q).includes(pin.id));
});

test('a pinned run already gone from the ticker comes back while in the feed', () => {
  let q = advance(emptyQueue(), feed([]), 0, null);
  const old = run();
  q = advance(q, feed([old]), 0, null);
  q = advance(q, feed([old]), QUEUE.judgedMs, null);
  assert.deepEqual(ids(q), []);
  q = advance(q, feed([old]), QUEUE.judgedMs + S, old.id);
  assert.deepEqual(ids(q), [old.id]);
});

test('without a verdict of accepted, a raised best score is a good run', () => {
  let q = advance(emptyQueue(), feed([]), 0, null);
  const score = (s: number) =>
    run({ user_id: 9, accepted: undefined, verdict: undefined, score: s });
  const a = score(30);
  q = advance(q, feed([a]), 0, null);
  const b = score(30);
  q = advance(q, feed([a, b]), S, null);
  const c = score(70);
  q = advance(q, feed([a, b, c]), 2 * S, null);
  const kinds = Object.fromEntries(onScreen(q).map((e) => [e.run.id, e.kind]));
  assert.equal(kinds[a.id], 'good');
  assert.equal(kinds[b.id], 'judged');
  assert.equal(kinds[c.id], 'good');
});

test('a quiet feed read every second changes nothing until a stay ends', () => {
  const seed = Array.from({ length: 3 }, () => run());
  let q = advance(emptyQueue(), feed(seed), 0, null);
  const reads = Array.from({ length: 59 }, () => feed(seed));
  q = play(q, reads, S, S);
  assert.deepEqual(
    ids(q),
    seed.map((r) => r.id),
  );
  q = advance(q, feed(seed), QUEUE.judgedMs, null);
  assert.deepEqual(ids(q), []);
});

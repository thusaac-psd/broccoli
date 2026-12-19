import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  DELIVERY_MS,
  DeliveryReads,
  feedName,
  LOOKUP_MS,
} from './deliveries.ts';

const LOOKUP = '/contests/1/feeds?kind=deliveries';
const FEED = {
  plugin_id: 'venue-desk',
  kind: 'deliveries',
  path: '/api/plugins/venue-desk/contests/1/deliveries',
  label: 'venue-desk.feed.deliveries',
};
const URL_OF = '/p/venue-desk/api/plugins/venue-desk/contests/1/deliveries';
const OUT = { user_id: 1, problem_id: 10, state: 'out' };

/** Lets every queued promise settle. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/**
 * A `DeliveryReads` over a fake server and a fake clock: each read takes
 * the next answer queued for its address (an answer is a status and a body,
 * or 0 for a read that reaches no server), and each wait is held until
 * `tick` lets it end.
 */
function harness({
  lookupAlways = false,
  lookups = [] as [number, unknown][],
} = {}) {
  const answers = new Map<string, [number, unknown][]>([[LOOKUP, lookups]]);
  const asked: string[] = [];
  const waits: { ms: number; end: () => void }[] = [];
  let changes = 0;
  const reads = new DeliveryReads({
    lookupUrl: LOOKUP,
    urlOf: (feed) => `/p/${feed.plugin_id}${feed.path}`,
    fetch: (url) => {
      asked.push(url);
      // An answer is queued for the address without the version held.
      const [status, body] = answers
        .get(url.replace(/[?&]version=[^&]*$/, ''))
        ?.shift() ?? [404, {}];
      if (status === 0) return Promise.reject(new TypeError('offline'));
      return Promise.resolve(new Response(JSON.stringify(body), { status }));
    },
    sleep: (ms, signal) =>
      new Promise<void>((resolve) => {
        const wait = { ms, end: resolve };
        waits.push(wait);
        signal.addEventListener('abort', () => resolve(), { once: true });
      }),
    onChange: () => {
      changes += 1;
    },
    lookupAlways,
  });
  const answer = (url: string, ...queued: [number, unknown][]) =>
    answers.set(url, [...(answers.get(url) ?? []), ...queued]);
  /** Ends the oldest wait still held, and lets what follows run. */
  const tick = async () => {
    const wait = waits.shift();
    assert.ok(wait, 'a wait is held');
    wait.end();
    await settle();
    return wait.ms;
  };
  return {
    reads,
    asked,
    answer,
    tick,
    waits,
    changes: () => changes,
  };
}

test('nothing is read until a map wants a feed, and nothing once it goes', async () => {
  const h = harness();
  await settle();
  assert.deepEqual(h.asked, []);
  h.answer(LOOKUP, [200, [FEED]]);
  h.answer(URL_OF, [200, { version: 'v1', deliveries: [OUT] }]);
  const stop = h.reads.want('venue-desk');
  await settle();
  assert.deepEqual(h.asked, [LOOKUP, URL_OF]);
  assert.deepEqual(h.reads.feeds?.[0]?.plugin_id, 'venue-desk');
  assert.deepEqual(h.reads.of('venue-desk'), [
    { user_id: 1, problem_id: 10, color: undefined, state: 'out' },
  ]);
  assert.equal(h.waits[0]?.ms, DELIVERY_MS.read);
  stop();
  // Its marks go with it, and the loop ends at its wait.
  assert.equal(h.reads.of('venue-desk'), null);
  await h.tick();
  assert.deepEqual(h.asked, [LOOKUP, URL_OF]);
  assert.equal(h.waits.length, 0);
});

test('a read sends the version it holds, and an answer of that version alone keeps the list', async () => {
  const h = harness();
  h.answer(LOOKUP, [200, [FEED]]);
  h.answer(
    URL_OF,
    [200, { version: 'v1', colors: { '10': '#d4a72c' }, deliveries: [OUT] }],
    [200, { version: 'v1' }],
    [200, { version: 'v2', deliveries: [] }],
  );
  h.reads.want('venue-desk');
  await settle();
  const first = h.reads.of('venue-desk');
  assert.deepEqual(first, [
    { user_id: 1, problem_id: 10, color: '#d4a72c', state: 'out' },
  ]);
  const changes = h.changes();
  await h.tick();
  assert.equal(h.asked[h.asked.length - 1], `${URL_OF}?version=v1`);
  // Unchanged: the same list, and nothing redraws.
  assert.equal(h.reads.of('venue-desk'), first);
  assert.equal(h.changes(), changes);
  await h.tick();
  assert.equal(h.asked[h.asked.length - 1], `${URL_OF}?version=v1`);
  assert.deepEqual(h.reads.of('venue-desk'), []);
  assert.equal(h.changes(), changes + 1);
});

test('two maps of one feed share one read, which stops when both go', async () => {
  const h = harness();
  h.answer(LOOKUP, [200, [FEED]]);
  h.answer(
    URL_OF,
    [200, { version: 'v0', deliveries: [] }],
    [200, { version: 'v0', deliveries: [] }],
  );
  const first = h.reads.want('venue-desk');
  const second = h.reads.want('venue-desk');
  await settle();
  assert.deepEqual(h.asked, [LOOKUP, URL_OF]);
  first();
  first();
  await h.tick();
  assert.deepEqual(h.asked, [LOOKUP, URL_OF, `${URL_OF}?version=v0`]);
  second();
  await h.tick();
  assert.equal(h.asked.length, 3);
});

test('failed reads back off to a minute; a refusal clears the marks, an outage keeps them', async () => {
  const h = harness();
  h.answer(LOOKUP, [200, [FEED]]);
  h.answer(
    URL_OF,
    [200, { version: 'v1', deliveries: [OUT] }],
    [0, null],
    [503, {}],
    [503, {}],
    [503, {}],
    [503, {}],
  );
  h.reads.want('venue-desk');
  await settle();
  assert.equal(await h.tick(), DELIVERY_MS.read);
  // No server reached: the last answer stays on the map.
  assert.notEqual(h.reads.of('venue-desk'), null);
  assert.equal(h.waits[0]?.ms, 2 * DELIVERY_MS.read);
  await h.tick();
  // The server refuses: nothing it said before is drawn.
  assert.equal(h.reads.of('venue-desk'), null);
  const waits = [];
  for (let i = 0; i < 4; i++) waits.push(await h.tick());
  assert.deepEqual(waits, [20_000, 40_000, DELIVERY_MS.most, DELIVERY_MS.most]);
  // A good answer brings the pace back.
  h.answer(URL_OF, [200, { version: 'v1', deliveries: [OUT] }]);
  await h.tick();
  assert.notEqual(h.reads.of('venue-desk'), null);
  assert.equal(h.waits[0]?.ms, DELIVERY_MS.read);
});

test('a feed the lookup stops listing draws nothing; the lookup is asked again each minute', async () => {
  const h = harness();
  h.answer(LOOKUP, [200, [FEED]], [200, []]);
  h.answer(
    URL_OF,
    ...Array.from({ length: 20 }, (): [number, unknown] => [
      200,
      { version: 'v1', deliveries: [OUT] },
    ]),
  );
  h.reads.want('venue-desk');
  await settle();
  for (let slept = 0; slept < LOOKUP_MS; slept += DELIVERY_MS.read) {
    assert.equal(h.asked.filter((u) => u === LOOKUP).length, 1);
    await h.tick();
  }
  assert.equal(h.asked.filter((u) => u === LOOKUP).length, 2);
  assert.equal(h.reads.feeds?.length, 0);
  assert.equal(h.reads.of('venue-desk'), null);
});

test('the editor keeps the lookup current with no map drawing a feed', async () => {
  const h = harness({
    lookupAlways: true,
    lookups: [
      [200, [FEED]],
      [200, [FEED, { ...FEED, plugin_id: 'b' }]],
    ],
  });
  await settle();
  assert.equal(h.reads.feeds?.length, 1);
  assert.equal(await h.tick(), LOOKUP_MS);
  assert.equal(h.reads.feeds?.length, 2);
  assert.ok(h.changes() >= 2);
  h.reads.close();
  await h.tick();
  assert.equal(h.waits.length, 0);
});

test('a feed is called by its own label, else by its plugin', () => {
  const names: Record<string, string> = {
    'venue-desk.feed.deliveries': 'Balloons',
    'plugin.b.name': 'Hand-outs',
  };
  const lookup = (key: string) => names[key];
  assert.equal(feedName(lookup, FEED), 'Balloons');
  assert.equal(
    feedName(lookup, { ...FEED, plugin_id: 'b', label: 'b.feed' }),
    'Hand-outs',
  );
});

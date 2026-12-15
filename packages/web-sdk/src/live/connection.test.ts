import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  LIVE_BUFFERED_RETRY_MS,
  LiveConnection,
  parseFrames,
} from './connection.ts';
import { livePace } from './pace.ts';
import {
  joinInvalidation,
  LIVE_SPREAD_MS,
  liveQueryPace,
  throttled,
} from './use-live.ts';

test('frames split on blank lines, keep the rest, and drop heartbeats', () => {
  const { frames, rest } = parseFrames(
    ': keep-alive\n\nevent: change\nid: 5-0\ndata: {"topic":"contest"}\n\nevent: rea',
  );
  assert.deepEqual(frames, [
    { event: 'change', id: '5-0', data: '{"topic":"contest"}' },
  ]);
  assert.equal(rest, 'event: rea');
  assert.deepEqual(parseFrames('data: a\r\ndata: b\r\n\r\n').frames, [
    { event: 'message', id: null, data: 'a\nb' },
  ]);
});

test('a live view polls ten times slower, and a stopped one stays stopped', () => {
  assert.equal(livePace(true, 30_000), 300_000);
  assert.equal(livePace(false, 30_000), 30_000);
  assert.equal(livePace(true, false), false);
});

/** A response whose body the test writes to, event by event. */
function streamResponse() {
  let controller!: ReadableStreamDefaultController<Uint8Array>;
  const body = new ReadableStream<Uint8Array>({
    start(c) {
      controller = c;
    },
  });
  const encoder = new TextEncoder();
  return {
    response: new Response(body, {
      status: 200,
      headers: { 'content-type': 'text/event-stream' },
    }),
    send(event: string, data: unknown, id?: string) {
      const idLine = id ? `id: ${id}\n` : '';
      controller.enqueue(
        encoder.encode(
          `event: ${event}\n${idLine}data: ${JSON.stringify(data)}\n\n`,
        ),
      );
    },
    end() {
      controller.close();
    },
  };
}

/** Lets the connection's pending reads and writes settle. */
async function settle() {
  for (let i = 0; i < 20; i += 1) await new Promise((r) => setImmediate(r));
}

function harness() {
  const opened: { url: string; init: RequestInit }[] = [];
  const answers: (() => Response | Promise<Response>)[] = [];
  const sleeps: number[] = [];
  let wake: (() => void) | null = null;
  let breakSilence: (() => void) | null = null;
  let shown = true;
  const visibilityListeners = new Set<() => void>();
  const connection = new LiveConnection('http://x/api/v1/', {
    fetch: async (url, init) => {
      opened.push({ url, init });
      const next = answers.shift();
      if (!next) return new Promise<Response>(() => {});
      return next();
    },
    sleep: (ms) => {
      sleeps.push(ms);
      return new Promise<void>((resolve) => {
        wake = resolve;
      });
    },
    random: () => 0,
    silence: (_ms, signal) =>
      new Promise<void>((resolve) => {
        breakSilence = resolve;
        signal.addEventListener('abort', () => resolve());
      }),
    visibility: {
      shown: () => shown,
      onChange: (listener) => {
        visibilityListeners.add(listener);
        return () => visibilityListeners.delete(listener);
      },
    },
  });
  return {
    connection,
    opened,
    answers,
    sleeps,
    wake: () => wake?.(),
    /** The open stream has been silent too long. */
    silent: () => breakSilence?.(),
    show: (value: boolean) => {
      shown = value;
      visibilityListeners.forEach((listener) => listener());
    },
  };
}

test('a stream goes live on ready, tells each topic its own changes, and every topic a reset', async () => {
  const h = harness();
  const stream = streamResponse();
  h.answers.push(() => stream.response);
  const heard: string[] = [];
  const offA = h.connection.subscribe('contest:4', 'clarifications', (s) =>
    heard.push(`clar:${s}`),
  );
  h.connection.subscribe('contest:4', 'submission', (s) =>
    heard.push(`sub:${s}`),
  );
  await settle();
  assert.equal(h.connection.getState(), 'polling');

  stream.send('ready', { reset: false, contests: [4] });
  await settle();
  assert.equal(h.connection.getState(), 'live');
  assert.deepEqual(heard, []);

  stream.send('change', { topic: 'submission', contest: 4, subject: 9 }, '1-0');
  stream.send('change', { topic: 'clarifications', contest: 4 }, '2-0');
  stream.send('reset', {});
  await settle();
  assert.deepEqual(heard, [
    'sub:9',
    'clar:undefined',
    'clar:undefined',
    'sub:undefined',
  ]);
  const headers = h.opened[0]?.init.headers as Record<string, string>;
  assert.equal(headers.Accept, 'text/event-stream');
  offA();
});

test('a dropped stream polls, then reconnects with the last id it heard', async () => {
  const h = harness();
  const first = streamResponse();
  const second = streamResponse();
  h.answers.push(
    () => first.response,
    () => second.response,
  );
  const states: string[] = [];
  h.connection.onState(() => states.push(h.connection.getState()));
  h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  first.send('ready', { reset: true, contests: [4] });
  first.send('change', { topic: 'contest', contest: 4 }, '7-1');
  await settle();
  first.end();
  await settle();
  assert.deepEqual(states, ['live', 'polling']);
  assert.equal(h.sleeps.length, 1);
  h.wake();
  await settle();
  const headers = h.opened[1]?.init.headers as Record<string, string>;
  assert.equal(headers['Last-Event-ID'], '7-1');
});

test('a page whose stream is off waits as long as the server asks', async () => {
  const h = harness();
  h.answers.push(
    () =>
      new Response(JSON.stringify({ code: 'LIVE_UPDATES_OFF' }), {
        status: 503,
        headers: { 'retry-after': '600' },
      }),
  );
  h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  assert.equal(h.connection.getState(), 'polling');
  assert.deepEqual(h.sleeps, [600_000]);
});

test('a contest the viewer may not see is never asked for again', async () => {
  const h = harness();
  h.answers.push(
    () => new Response(JSON.stringify({ code: 'NOT_FOUND' }), { status: 404 }),
  );
  h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  assert.deepEqual(h.sleeps, []);
  assert.equal(h.opened.length, 1);
});

test('a viewer who is not signed in is never asked for again', async () => {
  const h = harness();
  h.answers.push(
    () =>
      new Response(JSON.stringify({ code: 'TOKEN_MISSING' }), { status: 401 }),
  );
  h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  assert.deepEqual(h.sleeps, []);
  assert.equal(h.opened.length, 1);
});

test('an expired token reconnects at once, without backing off', async () => {
  const h = harness();
  const first = streamResponse();
  h.answers.push(() => first.response);
  h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  first.send('ready', { reset: false, contests: [4] });
  first.send('reauth', {});
  await settle();
  assert.deepEqual(h.sleeps, [0]);
});

test('the last listener stops the stream', async () => {
  const h = harness();
  const stream = streamResponse();
  h.answers.push(() => stream.response);
  const off = h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  stream.send('ready', { reset: false, contests: [4] });
  await settle();
  off();
  await settle();
  assert.equal(h.connection.getState(), 'polling');
  assert.equal(h.opened[0]?.init.signal?.aborted, true);
});

test('changes heard together run once, spread and no sooner than the interval', async () => {
  const runs: (number | undefined)[] = [];
  const waits: number[] = [];
  let clock = 0;
  const release: (() => void)[] = [];
  const t = throttled(
    (s) => runs.push(s),
    { spreadMs: 1_000, minIntervalMs: 5_000 },
    {
      random: () => 0.5,
      now: () => clock,
      wait: async (ms) => {
        waits.push(ms);
        await new Promise<void>((resolve) => release.push(resolve));
      },
      visible: async () => {},
    },
  );
  t.call(3);
  t.call(3);
  assert.deepEqual(waits, [500]);
  release.shift()?.();
  await settle();
  assert.deepEqual(runs, [3]);

  clock = 1_000;
  t.call(3);
  t.call(4);
  // The interval since the last run is what is left to wait.
  assert.deepEqual(waits, [500, 4_000]);
  release.shift()?.();
  await settle();
  assert.deepEqual(runs, [3, undefined]);
});

test('a change waits at least the least delay, so a cached read has turned over', () => {
  const waits: number[] = [];
  const t = throttled(
    () => {},
    { spreadMs: 1_000, minDelayMs: 2_500 },
    {
      random: () => 0.5,
      now: () => 0,
      wait: async (ms) => {
        waits.push(ms);
      },
      visible: async () => {},
    },
  );
  t.call(undefined);
  assert.deepEqual(waits, [3_000]);
});

test('a stream silent past its heartbeats is counted dead and asked for again', async () => {
  const h = harness();
  const first = streamResponse();
  h.answers.push(() => first.response);
  h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  first.send('ready', { reset: false, contests: [4] }, '3-0');
  await settle();
  assert.equal(h.connection.getState(), 'live');
  h.silent();
  await settle();
  assert.equal(h.connection.getState(), 'polling');
  // It was serving, so it asks again after the first wait, not a longer one.
  assert.deepEqual(h.sleeps, [2_000]);
  h.wake();
  await settle();
  const headers = h.opened[1]?.init.headers as Record<string, string>;
  // `ready` named where the stream stood.
  assert.equal(headers['Last-Event-ID'], '3-0');
});

test('a hidden page holds no stream, and asks again once shown', async () => {
  const h = harness();
  const first = streamResponse();
  h.answers.push(() => first.response);
  h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  first.send('ready', { reset: false, contests: [4] }, '5-0');
  await settle();
  h.show(false);
  assert.equal(h.connection.getState(), 'polling');
  assert.equal(h.opened[0]?.init.signal?.aborted, true);
  h.show(true);
  await settle();
  assert.equal(h.opened.length, 2);
  const headers = h.opened[1]?.init.headers as Record<string, string>;
  assert.equal(headers['Last-Event-ID'], '5-0');
});

test('a page hidden when it subscribes opens nothing until shown', async () => {
  const h = harness();
  h.show(false);
  h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  assert.equal(h.opened.length, 0);
  h.show(true);
  await settle();
  assert.equal(h.opened.length, 1);
});

test('a first stream does not make views read again what they just loaded, a resumed one does', async () => {
  const h = harness();
  const first = streamResponse();
  const second = streamResponse();
  h.answers.push(
    () => first.response,
    () => second.response,
  );
  const heard: (number | undefined)[] = [];
  h.connection.subscribe('contest:4', 'contest', (s) => heard.push(s));
  await settle();
  first.send('ready', { reset: true, contests: [4] }, '1-0');
  await settle();
  assert.deepEqual(heard, []);
  first.end();
  await settle();
  h.wake();
  await settle();
  second.send('ready', { reset: true, contests: [4] }, '9-0');
  await settle();
  assert.deepEqual(heard, [undefined]);
});

test('a first stream that opens after failed tries makes views read again what they polled meanwhile', async () => {
  const h = harness();
  const stream = streamResponse();
  h.answers.push(
    () =>
      new Response(JSON.stringify({ code: 'QUEUE_UNAVAILABLE' }), {
        status: 503,
        headers: { 'retry-after': '5' },
      }),
    () => stream.response,
  );
  const heard: (number | undefined)[] = [];
  h.connection.subscribe('contest:4', 'contest', (s) => heard.push(s));
  await settle();
  h.wake();
  await settle();
  stream.send('ready', { reset: true, contests: [4] }, '3-0');
  await settle();
  assert.equal(h.connection.getState(), 'live');
  assert.deepEqual(heard, [undefined]);
});

test('a stream refused for good is asked for again when a view subscribes later', async () => {
  const h = harness();
  h.answers.push(
    () => new Response(JSON.stringify({ code: 'NOT_FOUND' }), { status: 404 }),
  );
  h.connection.subscribe('contest:4', 'contest', () => {});
  await settle();
  assert.equal(h.opened.length, 1);
  h.connection.subscribe('contest:4', 'clarifications', () => {});
  await settle();
  assert.equal(h.opened.length, 2);
});

test('a tab holds one stream for the site and its contests, and routes each change to its channel', async () => {
  const h = harness();
  const stream = streamResponse();
  h.answers.push(() => stream.response);
  const heard: string[] = [];
  h.connection.subscribe('site', 'submission', (s) => heard.push(`site:${s}`));
  h.connection.subscribe('contest:4', 'submission', (s) =>
    heard.push(`c4:${s}`),
  );
  await settle();
  assert.equal(h.opened.length, 1);
  assert.equal(h.opened[0]?.url, 'http://x/api/v1/events?contests=4');
  stream.send('ready', { reset: false, contests: [4] }, '1-0');
  await settle();
  assert.deepEqual(h.connection.getStatus('site'), { state: 'live' });
  assert.deepEqual(h.connection.getStatus('contest:4'), { state: 'live' });
  stream.send('change', { topic: 'submission', subject: 1 }, '2-0');
  stream.send('change', { topic: 'submission', contest: 4, subject: 2 }, '3-0');
  stream.send('change', { topic: 'submission', contest: 5, subject: 3 }, '4-0');
  await settle();
  assert.deepEqual(heard, ['site:1', 'c4:2']);
});

test('joining another contest reconnects from the last event heard, without a failure', async () => {
  const h = harness();
  const first = streamResponse();
  const second = streamResponse();
  h.answers.push(
    () => first.response,
    () => second.response,
  );
  h.connection.subscribe('site', 'dlq', () => {});
  await settle();
  assert.equal(h.opened[0]?.url, 'http://x/api/v1/events');
  first.send('ready', { reset: false }, '6-0');
  await settle();
  const heard: (number | undefined)[] = [];
  h.connection.subscribe('contest:7', 'contest', (s) => heard.push(s));
  // Not joined yet: its views poll while the stream asks for it.
  assert.equal(h.connection.getStatus('contest:7').state, 'polling');
  await settle();
  assert.equal(h.opened[0]?.init.signal?.aborted, true);
  assert.equal(h.opened[1]?.url, 'http://x/api/v1/events?contests=7');
  const headers = h.opened[1]?.init.headers as Record<string, string>;
  assert.equal(headers['Last-Event-ID'], '6-0');
  assert.deepEqual(h.sleeps, []);
  second.send('ready', { reset: false, contests: [7] }, '6-0');
  await settle();
  assert.deepEqual(h.connection.getStatus('contest:7'), { state: 'live' });
  // Resumed with nothing lost: no view reads everything again.
  assert.deepEqual(heard, []);
});

test('a contest the stream did not join is refused while the site stays live', async () => {
  const h = harness();
  const stream = streamResponse();
  h.answers.push(() => stream.response);
  h.connection.subscribe('contest:9', 'contest', () => {});
  await settle();
  stream.send('ready', { reset: false, contests: [] });
  await settle();
  assert.deepEqual(h.connection.getStatus('site'), { state: 'live' });
  assert.deepEqual(h.connection.getStatus('contest:9'), {
    state: 'polling',
    reason: 'refused',
  });
});

test('a stream held back past its ready deadline counts as buffered and is asked for rarely', async () => {
  const h = harness();
  const stream = streamResponse();
  h.answers.push(() => stream.response);
  h.connection.subscribe('site', 'dlq', () => {});
  await settle();
  // Opened, but nothing arrives: a proxy holds the response back.
  h.silent();
  await settle();
  assert.deepEqual(h.connection.getStatus('site'), {
    state: 'polling',
    reason: 'buffered',
  });
  assert.deepEqual(h.sleeps, [LIVE_BUFFERED_RETRY_MS]);
});

test('each state says why views poll', async () => {
  const h = harness();
  assert.deepEqual(h.connection.getStatus('site'), {
    state: 'polling',
    reason: 'connecting',
  });
  h.answers.push(
    () =>
      new Response(JSON.stringify({ code: 'LIVE_UPDATES_OFF' }), {
        status: 503,
        headers: { 'retry-after': '600' },
      }),
  );
  h.connection.subscribe('site', 'dlq', () => {});
  await settle();
  assert.equal(h.connection.getStatus('site').reason, 'off');
  h.show(false);
  assert.equal(h.connection.getStatus('site').reason, 'hidden');
});

test('after a server restart, a reset reaches every seat spread over the window, never at once', async () => {
  // 200 seats, each with its own stream and a view throttled as views are.
  const waits: number[] = [];
  let seed = 1;
  const random = () => {
    // A fixed sequence, so the test is deterministic.
    seed = (seed * 48271) % 2147483647;
    return seed / 2147483647;
  };
  for (let seat = 0; seat < 200; seat += 1) {
    const h = harness();
    const stream = streamResponse();
    h.answers.push(() => stream.response);
    const view = throttled(
      () => {},
      {},
      {
        random,
        now: () => 0,
        wait: async (ms) => {
          waits.push(ms);
        },
        visible: async () => {},
      },
    );
    h.connection.subscribe('contest:4', 'plugin-a.board', view.call);
    await settle();
    stream.send('ready', { reset: false, contests: [4] }, '1-0');
    stream.send('reset', {});
    await settle();
  }
  assert.equal(waits.length, 200);
  // Spread across the whole window: no tenth of it holds more than a fifth.
  const buckets = new Array<number>(10).fill(0);
  for (const wait of waits) {
    assert.ok(wait >= 0 && wait <= LIVE_SPREAD_MS);
    buckets[Math.min(9, Math.floor((wait / LIVE_SPREAD_MS) * 10))] += 1;
  }
  assert.ok(Math.max(...buckets) <= 40, `${buckets}`);
});

test('a live query polls slowly while live, at its pace otherwise, and a poll-only one always at its pace', () => {
  assert.equal(liveQueryPace(5_000, undefined, true), 50_000);
  assert.equal(liveQueryPace(5_000, undefined, false), 5_000);
  assert.equal(liveQueryPace(5_000, undefined, null), 5_000);
  assert.equal(
    liveQueryPace((n: number | undefined) => (n ? 1_000 : false), 1, true),
    10_000,
  );
  assert.equal(
    liveQueryPace(() => false, undefined, true),
    false,
  );
  assert.equal(
    liveQueryPace(5_000, undefined, true, () => 7_000),
    7_000,
  );
});

test("a broadcast key's stream listens to its one contest's own route", async () => {
  const opened: string[] = [];
  const stream = streamResponse();
  const connection = new LiveConnection('http://x/api/v1', {
    contest: 3,
    fetch: async (url) => {
      opened.push(url);
      return stream.response;
    },
    sleep: () => new Promise<void>(() => {}),
    visibility: { shown: () => true, onChange: () => () => {} },
  });
  const heard: string[] = [];
  connection.subscribe('contest:3', 'plugin-a.show', () => heard.push('show'));
  await settle();
  assert.deepEqual(opened, ['http://x/api/v1/contests/3/events']);
  stream.send('ready', { reset: false, contests: [3] });
  stream.send('change', { topic: 'plugin-a.show', contest: 3 }, '1-0');
  await settle();
  assert.deepEqual(heard, ['show']);
  assert.equal(connection.getState(), 'live');
});

test('a path that holds back even the headers counts as buffered once the ready deadline passes', async () => {
  const h = harness();
  // No answer: the request stays pending, headers and all.
  h.connection.subscribe('site', 'dlq', () => {});
  await settle();
  assert.equal(h.opened.length, 1);
  h.silent();
  await settle();
  assert.deepEqual(h.connection.getStatus('site'), {
    state: 'polling',
    reason: 'buffered',
  });
  assert.equal(h.opened[0]?.init.signal?.aborted, true);
  assert.deepEqual(h.sleeps, [LIVE_BUFFERED_RETRY_MS]);
});

test('a stream left for another hands on nothing it had already read', async () => {
  const h = harness();
  const first = streamResponse();
  const second = streamResponse();
  h.answers.push(
    () => first.response,
    () => second.response,
  );
  const heard: string[] = [];
  h.connection.subscribe('site', 'dlq', () => heard.push('dlq'));
  await settle();
  first.send('ready', { reset: false }, '1-0');
  await settle();
  // Joining a contest stops the first stream; what it sends after is not
  // heard, and does not move where the next one resumes from.
  h.connection.subscribe('contest:2', 'contest', () => {});
  first.send('change', { topic: 'dlq' }, '9-0');
  await settle();
  assert.deepEqual(heard, []);
  const headers = h.opened[1]?.init.headers as Record<string, string>;
  assert.equal(headers['Last-Event-ID'], '1-0');
});

test('a contest past the most one stream joins says so', async () => {
  const h = harness();
  const stream = streamResponse();
  h.answers.push(() => stream.response);
  for (const id of [1, 2, 3, 4, 5]) {
    h.connection.subscribe(`contest:${id}`, 'contest', () => {});
  }
  await settle();
  assert.equal(h.opened[0]?.url, 'http://x/api/v1/events?contests=1,2,3,4');
  stream.send('ready', { reset: false, contests: [1, 2, 3, 4] });
  await settle();
  assert.deepEqual(h.connection.getStatus('contest:4'), { state: 'live' });
  assert.deepEqual(h.connection.getStatus('contest:5'), {
    state: 'polling',
    reason: 'full',
  });
});

test('a refused stream still says refused after the tab is hidden and shown', async () => {
  const h = harness();
  h.answers.push(
    () =>
      new Response(JSON.stringify({ code: 'TOKEN_MISSING' }), { status: 401 }),
  );
  h.connection.subscribe('site', 'dlq', () => {});
  await settle();
  assert.equal(h.connection.getStatus('site').reason, 'refused');
  h.show(false);
  assert.equal(h.connection.getStatus('site').reason, 'hidden');
  h.show(true);
  assert.equal(h.connection.getStatus('site').reason, 'refused');
  assert.equal(h.opened.length, 1);
});

test('views of one query share one subscription, read once per change, and leave it with the last', async () => {
  const h = harness();
  const stream = streamResponse();
  h.answers.push(() => stream.response);
  const reads: string[] = [];
  const immediate: typeof throttled = (run) => ({
    call: (subject) => run(subject),
    cancel: () => {},
  });
  const open = () => ({
    channel: 'contest:4' as const,
    topics: ['submission'],
    options: {},
    invalidate: () => reads.push('read'),
  });
  const leaveA = joinInvalidation(
    h.connection,
    'k',
    open,
    (s) => s === 1,
    immediate,
  );
  const leaveB = joinInvalidation(
    h.connection,
    'k',
    open,
    (s) => s === 2,
    immediate,
  );
  await settle();
  stream.send('ready', { reset: false, contests: [4] });
  stream.send('change', { topic: 'submission', contest: 4, subject: 2 }, '1-0');
  stream.send('change', { topic: 'submission', contest: 4, subject: 3 }, '2-0');
  stream.send('reset', {});
  await settle();
  // One read for subject 2 (B's), none for 3, one for the reset.
  assert.deepEqual(reads, ['read', 'read']);
  leaveA();
  await settle();
  assert.equal(h.opened[0]?.init.signal?.aborted, false);
  leaveB();
  await settle();
  assert.equal(h.opened[0]?.init.signal?.aborted, true);
});

test('a view that remounts keeps the subscription and the read a change asked for', async () => {
  const h = harness();
  const connection = h.connection;
  let opened = 0;
  let cancelled = 0;
  const kept: typeof throttled = () => ({
    call: () => {},
    cancel: () => {
      cancelled += 1;
    },
  });
  const open = () => {
    opened += 1;
    return {
      channel: 'contest:4' as const,
      topics: ['submission'],
      options: {},
      invalidate: () => {},
    };
  };
  const leave = joinInvalidation(connection, 'k', open, () => true, kept);
  // React runs a remounting view's cleanup, then its effect, in one commit.
  leave();
  const leaveAgain = joinInvalidation(connection, 'k', open, () => true, kept);
  await settle();
  assert.equal(opened, 1);
  assert.equal(cancelled, 0);
  leaveAgain();
  await settle();
  assert.equal(cancelled, 1);
});

test('a pace that reads the channel state is kept as it is while live', () => {
  const pace = (_: unknown, live: boolean) => (live ? 9_000 : 3_000);
  assert.equal(liveQueryPace(pace, undefined, true, null), 9_000);
  assert.equal(liveQueryPace(pace, undefined, false, null), 3_000);
  assert.equal(liveQueryPace(5_000, undefined, true, null), 5_000);
});

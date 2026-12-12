import assert from 'node:assert/strict';
import { test } from 'node:test';

import { LiveConnection, parseFrames } from './connection.ts';
import { livePace } from './pace.ts';
import { throttled } from './use-live.ts';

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
  const connection = new LiveConnection('http://x/api/v1/contests/4/events', {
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
  const offA = h.connection.subscribe('clarifications', (s) =>
    heard.push(`clar:${s}`),
  );
  h.connection.subscribe('submission', (s) => heard.push(`sub:${s}`));
  await settle();
  assert.equal(h.connection.getState(), 'polling');

  stream.send('ready', { reset: false });
  await settle();
  assert.equal(h.connection.getState(), 'live');
  assert.deepEqual(heard, []);

  stream.send('change', { topic: 'submission', subject: 9 }, '1-0');
  stream.send('change', { topic: 'clarifications' }, '2-0');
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
  h.connection.subscribe('contest', () => {});
  await settle();
  first.send('ready', { reset: true });
  first.send('change', { topic: 'contest' }, '7-1');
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
  h.connection.subscribe('contest', () => {});
  await settle();
  assert.equal(h.connection.getState(), 'polling');
  assert.deepEqual(h.sleeps, [600_000]);
});

test('a contest the viewer may not see is never asked for again', async () => {
  const h = harness();
  h.answers.push(
    () => new Response(JSON.stringify({ code: 'NOT_FOUND' }), { status: 404 }),
  );
  h.connection.subscribe('contest', () => {});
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
  h.connection.subscribe('contest', () => {});
  await settle();
  assert.deepEqual(h.sleeps, []);
  assert.equal(h.opened.length, 1);
});

test('an expired token reconnects at once, without backing off', async () => {
  const h = harness();
  const first = streamResponse();
  h.answers.push(() => first.response);
  h.connection.subscribe('contest', () => {});
  await settle();
  first.send('ready', { reset: false });
  first.send('reauth', {});
  await settle();
  assert.deepEqual(h.sleeps, [0]);
});

test('the last listener stops the stream', async () => {
  const h = harness();
  const stream = streamResponse();
  h.answers.push(() => stream.response);
  const off = h.connection.subscribe('contest', () => {});
  await settle();
  stream.send('ready', { reset: false });
  await settle();
  off();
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
  h.connection.subscribe('contest', () => {});
  await settle();
  first.send('ready', { reset: false }, '3-0');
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
  h.connection.subscribe('contest', () => {});
  await settle();
  first.send('ready', { reset: false }, '5-0');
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
  h.connection.subscribe('contest', () => {});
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
  h.connection.subscribe('contest', (s) => heard.push(s));
  await settle();
  first.send('ready', { reset: true }, '1-0');
  await settle();
  assert.deepEqual(heard, []);
  first.end();
  await settle();
  h.wake();
  await settle();
  second.send('ready', { reset: true }, '9-0');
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
  h.connection.subscribe('contest', (s) => heard.push(s));
  await settle();
  h.wake();
  await settle();
  stream.send('ready', { reset: true }, '3-0');
  await settle();
  assert.equal(h.connection.getState(), 'live');
  assert.deepEqual(heard, [undefined]);
});

test('a stream refused for good is asked for again when a view subscribes later', async () => {
  const h = harness();
  h.answers.push(
    () => new Response(JSON.stringify({ code: 'NOT_FOUND' }), { status: 404 }),
  );
  h.connection.subscribe('contest', () => {});
  await settle();
  assert.equal(h.opened.length, 1);
  h.connection.subscribe('clarifications', () => {});
  await settle();
  assert.equal(h.opened.length, 2);
});

import { expect, type Page, test } from '@playwright/test';

import {
  mockApi,
  type MockOptions,
  NOW,
  runClockSettled,
  type Viewer,
} from './api';

/** A change the stream tells: what `change` carries. */
export interface LiveChange {
  topic: string;
  contest?: number;
  subject?: number;
}

/**
 * Serves the tab's live stream (`GET /events`) from inside the page, held
 * open for as long as the page wants it (a page's own stream, or a broadcast
 * key's stream of one contest), where the API mock can only answer
 * once and close. It opens with `ready` for the contests asked, beats every
 * 15 s as the server does, and tells each change `sendLiveChange` names.
 * Without it, or after `takeLiveDown`, the mock answers that live updates
 * are off, and the page polls.
 */
export async function serveLiveStream(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const send = window.fetch.bind(window);
    const open = new Set<ReadableStreamDefaultController<Uint8Array>>();
    const encoder = new TextEncoder();
    let lastId = 0;
    const frame = (text: string) => {
      for (const stream of open) {
        try {
          stream.enqueue(encoder.encode(text));
        } catch {
          open.delete(stream);
        }
      }
    };
    const live = {
      down: false,
      opened: 0,
      change(change: unknown) {
        lastId += 1;
        frame(
          `event: change\nid: ${lastId}-0\ndata: ${JSON.stringify(change)}\n\n`,
        );
      },
      close() {
        for (const stream of open) {
          try {
            stream.close();
          } catch {
            // Already closed by the page.
          }
        }
        open.clear();
      },
    };
    (window as unknown as { __live: typeof live }).__live = live;
    setInterval(() => frame(': beat\n\n'), 15_000);
    window.fetch = (input, init) => {
      const url = new URL(
        typeof input === 'string'
          ? input
          : input instanceof URL
            ? input.href
            : input.url,
        location.href,
      );
      // A page's own stream, or a broadcast key's stream of one contest.
      const keyed = /\/api\/v1\/contests\/(\d+)\/events$/.exec(url.pathname);
      if (live.down || (!keyed && !/\/api\/v1\/events$/.test(url.pathname))) {
        return send(input, init);
      }
      live.opened += 1;
      const contests = keyed
        ? [Number(keyed[1])]
        : (url.searchParams.get('contests') ?? '')
            .split(',')
            .filter(Boolean)
            .map(Number);
      const body = new ReadableStream<Uint8Array>({
        start(stream) {
          open.add(stream);
          stream.enqueue(
            encoder.encode(
              `event: ready\nid: ${lastId}-0\ndata: ${JSON.stringify({
                reset: true,
                contests,
              })}\n\n`,
            ),
          );
          init?.signal?.addEventListener('abort', () => {
            open.delete(stream);
            try {
              stream.error(new DOMException('aborted', 'AbortError'));
            } catch {
              // Already closed.
            }
          });
        },
      });
      return Promise.resolve(
        new Response(body, {
          headers: { 'content-type': 'text/event-stream' },
        }),
      );
    };
  });
}

/** Tells every open stream of the page that `change` happened. */
export async function sendLiveChange(page: Page, change: LiveChange) {
  await page.evaluate(
    (c) =>
      (
        window as unknown as { __live: { change(c: unknown): void } }
      ).__live.change(c),
    change,
  );
}

/**
 * Ends every stream and answers from now on that live updates are off, as
 * a server with them turned off does: the page polls.
 */
export async function takeLiveDown(page: Page) {
  await page.evaluate(() => {
    const live = (
      window as unknown as { __live: { down: boolean; close(): void } }
    ).__live;
    live.down = true;
    live.close();
  });
}

/**
 * Counts the page's reads of the API paths `path` matches, and of those
 * only the ones whose query `search` matches.
 */
export function countReads(
  page: Page,
  path: RegExp,
  search?: RegExp,
): () => number {
  let reads = 0;
  page.on('request', (request) => {
    if (request.method() !== 'GET') return;
    const url = new URL(request.url());
    if (!path.test(url.pathname.replace(/^\/api\/v1/, ''))) return;
    if (search && !search.test(url.search)) return;
    reads += 1;
  });
  return () => reads;
}

/**
 * Waits until the page's stream is open and every view settled on it (a
 * view that joins a contest late reopens the stream, and reads once).
 */
export async function settleLive(page: Page, quietMs = 5_000) {
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as unknown as { __live: { opened: number } }).__live.opened,
      ),
    )
    .toBeGreaterThan(0);
  await runClockSettled(page, quietMs, 1_000);
}

/**
 * How far the SDK spreads a live read past its delay (`LIVE_SPREAD_MS`)
 * unless a view sets its own `spreadMs`.
 */
export const LIVE_SPREAD_MS = 2_000;

/**
 * The proof every live view gives: while the stream is live, the view reads
 * nothing in `quietMs`, then reads again once `change` is told, by
 * `readWithinMs` of page time. A read the page made in that time is counted
 * even when its request reaches the test after the clock stopped; a read
 * the page never makes fails the check.
 */
export async function expectReadOnChange(
  page: Page,
  reads: () => number,
  change: LiveChange,
  quietMs = 5_000,
  readWithinMs = quietMs,
) {
  await settleLive(page, quietMs);
  const before = reads();
  await runClockSettled(page, quietMs, 1_000);
  expect(reads(), 'a live view reads nothing unasked').toBe(before);
  await sendLiveChange(page, change);
  await runClockSettled(page, readWithinMs, 1_000);
  // The clock stands still here, so nothing new is scheduled while this
  // waits: only a read already made can arrive.
  await expect
    .poll(reads, { message: 'a change the view hears reads it again' })
    .toBe(before + 1);
}

/**
 * The page time within which `view` reads a change: its delay, its spread
 * as the page's `Math.random` draws it, and one clock step for the read to
 * start; never less than `quietMs`.
 */
export function readWithinMs(view: LiveView): number {
  const spread = (view.spreadMs ?? LIVE_SPREAD_MS) * (view.random ?? 1);
  return Math.max(view.quietMs ?? 5_000, (view.delayMs ?? 0) + spread + 1_000);
}

/**
 * The fallback every live view keeps: with the stream down, the view reads
 * again within `withinMs`, at its own pace, without any change told.
 */
export async function expectPollsWhileDown(
  page: Page,
  reads: () => number,
  withinMs: number,
) {
  await takeLiveDown(page);
  const before = reads();
  await runClockSettled(page, withinMs, 1_000);
  expect(reads(), 'a view whose stream is down still polls').toBeGreaterThan(
    before,
  );
}

/** A view that reads changing data live, as its checks open it. */
export interface LiveView {
  name: string;
  viewer: Viewer;
  path: string;
  /** What the mock serves besides the core: plugins, a contest type. */
  served?: Pick<MockOptions, 'plugins' | 'contestType' | 'pluginRoutes'>;
  /** The API path the view reads, without `/api/v1`. */
  reads: RegExp;
  /** Of those reads, the ones whose query this matches (all by default). */
  readsQuery?: RegExp;
  /** Brings the view up once the page loads, such as by opening a dialog. */
  show?: (page: Page) => Promise<void>;
  /** How long it stays quiet, and how soon it reads a change (5 s). */
  quietMs?: number;
  /** The `minDelayMs` its live read waits before it reads (0). */
  delayMs?: number;
  /** The `spreadMs` its live read sets (the SDK's `LIVE_SPREAD_MS`). */
  spreadMs?: number;
  change: LiveChange;
  /** How long its own poll may take while the stream is down. */
  pollsWithinMs: number;
  /** Serves what keeps the view polling, after the mock. */
  pending?: (page: Page) => Promise<void>;
  /**
   * What the page's `Math.random` answers, for a view whose reads are
   * spread over a whole poll (a board): 0 reads at once.
   */
  random?: number;
}

/** Opens `view` on a page with the live stream served, counting its reads. */
export async function openLiveView(
  page: Page,
  view: LiveView,
  pending: boolean,
) {
  await page.clock.install({ time: NOW });
  await serveLiveStream(page);
  await mockApi(page, view.viewer, view.served);
  // After the mock, which seeds the page's `Math.random` itself.
  if (view.random !== undefined) {
    await page.addInitScript((value) => {
      Math.random = () => value;
    }, view.random);
  }
  if (pending) await view.pending?.(page);
  const reads = countReads(page, view.reads, view.readsQuery);
  await page.goto(view.path);
  await view.show?.(page);
  // The view's first read comes once what it waits on has arrived (the
  // contest, a plugin's bundle), however long the network takes: until it
  // has, neither check can tell that read from one the view was not asked
  // for, or from a poll.
  await expect
    .poll(reads, { message: 'the view reads what it shows as it opens' })
    .toBeGreaterThan(0);
  return reads;
}

/**
 * The two checks every live view passes: it reads again when the stream
 * tells it its topic changed (and not before), and it still polls at its own
 * pace once the stream is down.
 */
export function liveViewChecks(views: readonly LiveView[]) {
  for (const view of views) {
    test(`${view.name} reads again when the stream tells of a change`, async ({
      page,
    }) => {
      const reads = await openLiveView(page, view, false);
      await expectReadOnChange(
        page,
        reads,
        view.change,
        view.quietMs,
        readWithinMs(view),
      );
    });

    test(`${view.name} still polls once the stream is down`, async ({
      page,
    }) => {
      const reads = await openLiveView(page, view, true);
      await expectPollsWhileDown(page, reads, view.pollsWithinMs);
    });
  }
}

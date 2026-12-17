import assert from 'node:assert/strict';
import { mock, test } from 'node:test';

import { pollInterval } from './poll.ts';

// TanStack runs no timers where there is no `window` (a server render); the
// page is a browser, so the test is one too.
Object.assign(globalThis, { window: globalThis });
const { QueryClient, QueryObserver } = await import('@tanstack/react-query');

test('a query two views poll at different paces is read while the page renders', async () => {
  // TanStack restarts an observer's timer whenever its interval changes, and
  // a page re-renders every second (a clock): each view's interval must stay
  // put between renders, or no timer ever fires.
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'] });
  try {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, gcTime: Infinity } },
    });
    let reads = 0;
    const queryKey = ['relay'];
    const queryFn = () => {
      reads += 1;
      return Promise.resolve({ teams: reads });
    };
    let seed = 0;
    // A fixed sequence of draws, so the test reads the same every run.
    const random = () => [0.3, 0.9, 0.1, 0.6, 0.4][seed++ % 5];
    const options = (pace: number) => ({
      queryKey,
      queryFn,
      refetchInterval: pollInterval(pace, { random }),
      refetchIntervalInBackground: true,
    });
    const auto = new QueryObserver(client, options(5_000));
    const wall = new QueryObserver(client, options(2_000));
    const stopAuto = auto.subscribe(() => {});
    const stopWall = wall.subscribe(() => {});
    await Promise.resolve();
    const first = reads;
    for (let second = 0; second < 30; second += 1) {
      // A render: every view hands TanStack its options again.
      auto.setOptions(options(5_000));
      wall.setOptions(options(2_000));
      mock.timers.tick(1_000);
      for (let i = 0; i < 5; i += 1) await Promise.resolve();
    }
    stopAuto();
    stopWall();
    client.clear();
    // Over 30 s the faster view reads about every 2 s (each tick is 1 s).
    assert.ok(reads - first >= 12, `read ${reads - first} times in 30 s`);
  } finally {
    mock.timers.reset();
  }
});

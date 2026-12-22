import {
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import {
  countReads,
  liveViewChecks,
  serveLiveStream,
  settleLive,
} from '../../../../packages/web/e2e/live';
import { broadcastKey } from './data';
import { keyOf, studio } from './studio';

// The studio's views that hear the show read again when the stream says it
// changed, and poll while it is down. What moves with heartbeats (sources,
// machines, the relay's report, keys' last use) only polls.

const served = { plugins: ['studio'] };

/** The console also makes its own broadcast key and reads the sources. */
const consolePage = {
  plugins: ['studio'],
  pluginRoutes: [
    [
      'POST',
      /^\/contests\/1\/broadcast-keys$/,
      () => ({
        key: keyOf('overlay'),
        broadcast_key: broadcastKey(9, 'console'),
      }),
    ],
    ['GET', /^\/contests\/1\/broadcast\/sources$/, () => ({ sources: [] })],
  ] satisfies MockRoute[],
};

const tab = (name: string) => async (page: Page) => {
  await page.getByRole('tab', { name }).click();
};

// The console is a desk at laptop width, as its own checks say.
test.describe('the director console', () => {
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'a desk at laptop width',
  );

  liveViewChecks([
    {
      name: "the console's log of moves",
      viewer: 'admin',
      path: '/contests/1/studio',
      served: consolePage,
      show: tab('Log'),
      reads: /^\/p\/studio\/api\/plugins\/studio\/contests\/1\/log$/,
      change: { topic: 'studio.show', contest: 1 },
      pollsWithinMs: 15_000,
    },
    {
      name: "the console's slates",
      viewer: 'admin',
      path: '/contests/1/studio',
      served: consolePage,
      reads: /^\/p\/studio\/api\/plugins\/studio\/contests\/1\/slates$/,
      change: { topic: 'studio.slates', contest: 1 },
      pollsWithinMs: 10_000,
    },
  ]);

  // The director's heartbeats change nothing and are announced to no one,
  // yet how long ago one came is what says Auto is live: the console keeps
  // reading the suggestions every 2 s while the stream is live.
  test('reads the suggestions at a steady pace while the stream is live', async ({
    page,
  }) => {
    await page.clock.install({ time: NOW });
    await serveLiveStream(page);
    await mockApi(page, 'admin', {
      ...consolePage,
      pluginRoutes: [
        ...consolePage.pluginRoutes,
        studio('GET /suggestions', () => ({
          version: 1,
          stale: false,
          heard_ms_ago: 0,
          engine: 'director@0.1.0',
          list: [],
        })),
      ],
    });
    const reads = countReads(
      page,
      /^\/p\/studio\/api\/plugins\/studio\/contests\/1\/suggestions$/,
    );
    await page.goto('/contests/1/studio');
    await settleLive(page);
    const before = reads();
    for (let second = 0; second < 10; second++) {
      await page.clock.runFor(1_000);
    }
    await expect.poll(() => reads() - before).toBeGreaterThanOrEqual(4);
  });
});

liveViewChecks([
  {
    name: 'the recording setup',
    viewer: 'admin',
    path: '/contests/1/studio/setup',
    served,
    show: tab('Recording'),
    reads: /^\/p\/studio\/api\/plugins\/studio\/contests\/1\/recording$/,
    change: { topic: 'studio.recording', contest: 1 },
    // Its 10 s poll keeps its pace while live: the checks stay inside it.
    quietMs: 3_000,
    pollsWithinMs: 15_000,
  },
]);

// The MC's tablet reads the director's suggestions with its desk key, which
// hears no change of them (the topic goes to staff alone): it keeps reading
// them every 2 s while the stream is live.
test('the MC tablet reads the suggestions at a steady pace while the stream is live', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await serveLiveStream(page);
  await mockApi(page, 'guest', {
    plugins: ['studio'],
    pluginRoutes: [
      studio('GET /suggestions', () => ({
        version: 1,
        stale: false,
        heard_ms_ago: 0,
        engine: 'director@0.1.0',
        list: [],
      })),
    ],
  });
  const reads = countReads(
    page,
    /^\/p\/studio\/api\/plugins\/studio\/contests\/1\/suggestions$/,
  );
  await page.goto(`/screen/contests/1/mc#key=${keyOf('desk')}`);
  await settleLive(page);
  const before = reads();
  for (let second = 0; second < 10; second++) {
    await page.clock.runFor(1_000);
  }
  await expect.poll(() => reads() - before).toBeGreaterThanOrEqual(4);
});

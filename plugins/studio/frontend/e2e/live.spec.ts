import {
  type MockRoute,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import { liveViewChecks } from '../../../../packages/web/e2e/live';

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
        key: 'bk_live_e2e',
        broadcast_key: { id: 9, label: 'console' },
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

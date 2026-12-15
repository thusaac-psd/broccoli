import { liveViewChecks } from '../../../../packages/web/e2e/live';

// The runners' views read the balloons again when the stream says they
// moved, and poll while it is down.

const served = { plugins: ['balloons'] };

liveViewChecks([
  {
    name: 'the balloon board',
    viewer: 'admin',
    path: '/contests/1/balloons',
    served,
    reads: /^\/p\/balloons\/api\/plugins\/balloons\/contests\/1\/board$/,
    change: { topic: 'balloons.board', contest: 1 },
    pollsWithinMs: 10_000,
  },
  {
    name: 'the list of teams waiting for balloons',
    viewer: 'admin',
    path: '/contests/1/balloons',
    served,
    reads: /^\/p\/balloons\/api\/plugins\/balloons\/contests\/1\/teams$/,
    change: { topic: 'balloons.board', contest: 1 },
    pollsWithinMs: 10_000,
  },
  {
    name: 'the waiting balloons in the sidebar',
    viewer: 'admin',
    path: '/contests/1',
    served,
    // A phone folds the sidebar away.
    show: async (page) => {
      if ((page.viewportSize()?.width ?? 1280) < 768) {
        await page.getByRole('button', { name: 'Toggle sidebar' }).click();
      }
    },
    reads: /^\/p\/balloons\/api\/plugins\/balloons\/contests\/1\/summary$/,
    change: { topic: 'balloons.board', contest: 1 },
    // Its 15 s poll keeps its pace while live: the checks stay inside it.
    quietMs: 3_000,
    pollsWithinMs: 20_000,
  },
]);

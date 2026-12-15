import { liveViewChecks } from '../../../../packages/web/e2e/live';

// A contestant's own print jobs are read again when one of them moves, and
// polled while the stream is down.

liveViewChecks([
  {
    name: "a contestant's print jobs",
    viewer: 'contestant',
    // The coding tab's sidebar holds the panel.
    path: '/contests/1/problems/1?tab=coding',
    served: { plugins: ['print'] },
    reads: /^\/p\/print\/api\/plugins\/print\/jobs\/mine$/,
    change: { topic: 'print.jobs', contest: 1 },
    // Its poll, every 10 s while the stream is down, is ten times as seldom
    // while live: the checks stay inside the first 10 s.
    quietMs: 3_000,
    pollsWithinMs: 15_000,
  },
]);

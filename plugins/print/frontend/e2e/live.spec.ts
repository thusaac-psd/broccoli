import { liveViewChecks } from '../../../../packages/web/e2e/live';

// A contestant's own print jobs, and the staff's queue, are read again when
// a job is sent or moves, and polled while the stream is down.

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
  {
    name: "the staff's print queue",
    viewer: 'admin',
    path: '/contests/1/print',
    served: { plugins: ['print'] },
    reads: /^\/p\/print\/api\/plugins\/print\/admin\/jobs$/,
    // Told on the site, where the queue lists every contest's jobs.
    change: { topic: 'print.jobs' },
    pollsWithinMs: 15_000,
  },
]);

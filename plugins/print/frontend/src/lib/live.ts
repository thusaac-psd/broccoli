import type { ServerTablePoll } from '@broccoli/web-sdk/hooks';
import { SITE_CHANNEL } from '@broccoli/web-sdk/live';

/**
 * How the staff queue keeps current: every new job and every move is told
 * to the queue's staff on the site (`print.jobs`), whichever contest it is
 * in, so each page of the queue reads again then, no more often than it
 * polled.
 */
export const JOBS_POLL: ServerTablePoll = {
  everyMs: 10_000,
  live: {
    channel: SITE_CHANNEL,
    topics: 'print.jobs',
    invalidates: ['print', 'jobs'],
    minIntervalMs: 10_000,
  },
};

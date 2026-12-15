import { type LiveSource, SITE_CHANNEL } from '@broccoli/web-sdk/live';

/** How often the dead letter queue is read while its channel is not live. */
export const DLQ_POLL_MS = 10_000;

/**
 * Where the dead letter queue's views hear that it changed (`dlq`, told to
 * whoever holds `dlq:manage` whenever a letter arrives, is retried or is
 * resolved, by any path): the stats and every page of the list read again
 * through one subscription, no more often than they polled.
 */
export const DLQ_LIVE: LiveSource = {
  channel: SITE_CHANNEL,
  topics: 'dlq',
  invalidates: ['dlq'],
  minIntervalMs: DLQ_POLL_MS,
};

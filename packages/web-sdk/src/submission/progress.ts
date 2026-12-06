import type { ClosedBy, ShownStatus, Withheld } from '@/submission/types';

import { PLUGIN_OUTAGE_POLL_MS } from '../hooks/poll.ts';
import { isTerminalStatus } from './utils.ts';

/** What of a submission's response decides where it stands. */
export interface SubmissionOutcome {
  status?: ShownStatus;
  withheld?: Withheld | null;
  /** Set while the submission waits for a plugin it needs (`ClosedBy`). */
  parked_by?: ClosedBy | null;
}

/**
 * Where a submission stands, as one viewer sees it. Everything that shows a
 * submission's progress (its badge, its score, its result card, a spinner)
 * and everything that polls it reads this, so they never disagree.
 *
 * - `judging`: queued or being judged now.
 * - `waiting`: not decided, and parked until a plugin it needs is back
 *   (`parked_by`), or withheld while its contest's plugin is out. Temporary: it
 *   moves again once an administrator acts or the plugin answers.
 * - `hidden`: the contest hides the outcome from this viewer; asking again
 *   shows it hidden again until the server releases it.
 * - `final`: the outcome is decided.
 */
export type SubmissionPhase = 'judging' | 'waiting' | 'hidden' | 'final';

export function submissionPhase({
  status,
  withheld,
  parked_by,
}: SubmissionOutcome): SubmissionPhase {
  if (status == null) {
    return withheld?.reason === 'plugin_outage' ? 'waiting' : 'hidden';
  }
  if (isTerminalStatus(status)) return 'final';
  return parked_by ? 'waiting' : 'judging';
}

/** How often a submission being judged is asked for. */
export const JUDGING_POLL_MS = 1_000;

/**
 * The pace every poller of a submission or code run follows: `false` once
 * nothing more can change for this viewer.
 */
export function submissionPollPace(outcome: SubmissionOutcome): number | false {
  const phase = submissionPhase(outcome);
  switch (phase) {
    case 'judging':
      return JUDGING_POLL_MS;
    case 'waiting':
      return PLUGIN_OUTAGE_POLL_MS;
    case 'hidden':
    case 'final':
      return false;
    default:
      return phase satisfies never;
  }
}

/**
 * How often a list of submissions is asked for again. A list costs more than
 * one submission and thousands of contestants may hold one open, so a row
 * being judged is re-read at this pace, not `JUDGING_POLL_MS`.
 */
export const LIST_POLL_MS = 5_000;

/**
 * The pace a list of submissions polls at: the soonest any of its rows can
 * change, never faster than `LIST_POLL_MS`, and `false` once every row is
 * settled (final or hidden), so a list the viewer leaves open costs nothing.
 */
export function listPollPace(
  rows: readonly SubmissionOutcome[] | undefined,
): number | false {
  let soonest: number | false = false;
  for (const row of rows ?? []) {
    const pace = submissionPollPace(row);
    if (pace === false) continue;
    const listed = Math.max(pace, LIST_POLL_MS);
    soonest = soonest === false ? listed : Math.min(soonest, listed);
  }
  return soonest;
}

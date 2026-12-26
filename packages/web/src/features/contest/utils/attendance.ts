import type { Contest } from '@broccoli/web-sdk/contest';

/** Staff look for missing contestants from this long before the start. */
const OPENS_BEFORE_MS = 60 * 60_000;

/**
 * Whether anyone is expected at their seat in `contest` at `nowMs`, the
 * server's clock: from an hour before it starts until its last contestant is
 * done, with every pause and extra time counted. While the contest, or one
 * contestant alone, is paused, the end moves with the pause.
 */
export function attendanceExpected(
  contest: Pick<Contest, 'start_time' | 'timeline'>,
  nowMs: number,
): boolean {
  const { closes_at, paused_since, held_since } = contest.timeline;
  return (
    nowMs >= Date.parse(contest.start_time) - OPENS_BEFORE_MS &&
    (!!paused_since || !!held_since || nowMs < Date.parse(closes_at))
  );
}

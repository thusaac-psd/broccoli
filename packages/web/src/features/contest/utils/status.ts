import {
  type ContestClockInputs,
  contestCountdown,
  type ContestPhase,
  type ContestWindowInputs,
} from '@broccoli/web-sdk/contest';
import type { I18nContextValue } from '@broccoli/web-sdk/i18n';
import type { BadgeProps } from '@broccoli/web-sdk/ui';

import type { MessageKey } from '@/lib/i18n/catalog';

/**
 * Where a contest is now, as the server reports it in every contest
 * response. The server decides it on its own clock; the web never derives it
 * from the timeline.
 */
export type { ContestPhase };

/**
 * A contest's state as an admin sees it: its phase, with an unactivated
 * contest told apart by whether it has an activate time at all (a draft only
 * `contest:manage` sees) or is waiting for it (scheduled).
 */
export type ContestStatus =
  | 'draft'
  | 'scheduled'
  | Exclude<ContestPhase, 'unactivated'>;

/** The fields of a contest response that decide its status. */
export interface ContestStatusSource {
  phase: ContestPhase;
  activate_time?: string | null;
}

export function contestStatus(contest: ContestStatusSource): ContestStatus {
  if (contest.phase !== 'unactivated') return contest.phase;
  return contest.activate_time ? 'scheduled' : 'draft';
}

/**
 * The phase as the viewer lives it at `nowMs` (the server's clock), what the
 * contest page's countdown says: a running contest is still to come before
 * a late starter's own start (`my_window`), and over once their own end, or
 * the contest's for everyone who started on time, has passed while later
 * starters still run.
 */
export function viewerPhase(
  contest: ContestClockInputs & { my_window?: ContestWindowInputs | null },
  nowMs: number,
): ContestPhase {
  if (contest.phase !== 'running') return contest.phase;
  const { kind } = contestCountdown(contest, nowMs, contest.my_window);
  if (kind === 'upcoming' || kind === 'ended') return kind;
  return 'running';
}

/** Whether the contest has started: running, ended, or deactivated after. */
export function phaseHasStarted(phase: ContestPhase): boolean {
  return phase === 'running' || phase === 'ended' || phase === 'deactivated';
}

/** Whether the contest has ended: ended, or deactivated after. */
export function phaseHasEnded(phase: ContestPhase): boolean {
  return phase === 'ended' || phase === 'deactivated';
}

const STATUS_BADGES: Record<
  ContestStatus,
  { key: MessageKey; variant: NonNullable<BadgeProps['variant']> }
> = {
  draft: { key: 'contests.draft', variant: 'outline' },
  scheduled: { key: 'contests.scheduled', variant: 'outline' },
  upcoming: { key: 'contests.upcoming', variant: 'outline' },
  running: { key: 'contests.running', variant: 'default' },
  ended: { key: 'contests.ended', variant: 'secondary' },
  deactivated: { key: 'contests.deactivated', variant: 'secondary' },
};

export function getContestStatus(
  contest: ContestStatusSource,
  t: I18nContextValue['t'],
): { label: string; variant: NonNullable<BadgeProps['variant']> } {
  const { key, variant } = STATUS_BADGES[contestStatus(contest)];
  return { label: t(key), variant };
}

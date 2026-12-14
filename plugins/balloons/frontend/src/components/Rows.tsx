import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { Check, Star } from 'lucide-react';
import type { ReactNode } from 'react';

import { minutesSince, waitTone } from '../lib/board';
import type { Balloon, Problem, Team } from '../types';
import { BalloonDot } from './BalloonChip';

/** "7 min", amber after 5 and red after 10. */
export function Wait({ since, now }: { since: number | null; now: number }) {
  const { t } = useTranslation();
  const minutes = minutesSince(since, now);
  const tone = waitTone(minutes);
  return (
    <span
      className={cn(
        'shrink-0 text-xs tabular-nums text-muted-foreground',
        tone === 'warn' && 'font-semibold text-amber-700 dark:text-amber-400',
        tone === 'late' && 'font-semibold text-red-600 dark:text-red-400',
      )}
    >
      {t('balloons.row.minutes', { minutes: String(minutes) })}
    </span>
  );
}

/** The seat, large, or a dash when the team has none. */
function Seat({ team }: { team: Team | null }) {
  const { t } = useTranslation();
  return (
    <span
      className={cn(
        'w-16 shrink-0 truncate text-lg font-bold leading-tight tabular-nums',
        !team?.seat && 'text-sm font-medium text-muted-foreground',
      )}
      title={team?.seat ?? undefined}
    >
      {team?.seat ?? t('balloons.row.noSeat')}
    </span>
  );
}

/** The team's name, and its room when the list spans rooms. */
function Who({ team, room }: { team: Team | null; room: boolean }) {
  const { t } = useTranslation();
  return (
    <p className="truncate text-sm font-medium sm:w-56 sm:shrink-0">
      {team?.display_name ?? t('balloons.row.unknownTeam')}
      {room && team?.room && (
        <span className="ml-1.5 font-normal text-muted-foreground">
          {team.room}
        </span>
      )}
    </p>
  );
}

/** The balloons owed, a star on a first solve, then the ones it has. */
function Balloons({
  balloons,
  has,
  problems,
}: {
  balloons: Balloon[];
  has: number[];
  problems: Map<number, Problem>;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const owned = has
    .map((id) => problems.get(id))
    .filter((p): p is Problem => p !== undefined);
  return (
    <div className="mt-1 flex min-w-0 flex-wrap items-center gap-1 sm:mt-0">
      {balloons.map((b) => {
        const problem = problems.get(b.problem_id);
        if (!problem) return null;
        return (
          <span key={b.problem_id} className="relative inline-flex">
            <BalloonDot problem={problem} />
            {b.first_solve && (
              <Star
                className="absolute -right-1 -top-1 h-3.5 w-3.5 fill-amber-400 text-amber-600"
                aria-label={t('balloons.row.firstSolve', {
                  label: problem.label,
                })}
              />
            )}
          </span>
        );
      })}
      {owned.length > 0 && (
        <span
          className="ml-1.5 inline-flex items-center gap-0.5 border-l pl-2 opacity-70"
          aria-label={t('balloons.row.has', {
            labels: format.list(owned.map((p) => p.label)),
          })}
        >
          <Check
            className="h-3 w-3 text-muted-foreground"
            aria-hidden
            strokeWidth={3}
          />
          {owned.map((p) => (
            <BalloonDot key={p.problem_id} problem={p} size="sm" />
          ))}
        </span>
      )}
    </div>
  );
}

interface TeamRowProps {
  team: Team | null;
  balloons: Balloon[];
  has: number[];
  problems: Map<number, Problem>;
  /** Show the room beside the name: the list spans rooms. */
  room: boolean;
  /** Right of the row: a wait, buttons. */
  end?: ReactNode;
  /** Tapping the row selects it. */
  selected?: boolean;
  onToggle?: () => void;
}

/**
 * One team's balloons on one line, read walking the room: seat, team, the
 * balloons to bring, then the wait or what to do.
 */
export function TeamRow({
  team,
  balloons,
  has,
  problems,
  room,
  end,
  selected,
  onToggle,
}: TeamRowProps) {
  const { t } = useTranslation();
  const first = balloons.some((b) => b.first_solve);
  const body = (
    <>
      {onToggle && (
        <span
          aria-hidden
          className={cn(
            'flex h-5 w-5 shrink-0 items-center justify-center rounded border-2',
            selected
              ? 'border-primary bg-primary-solid text-primary-solid-foreground'
              : 'border-muted-foreground/40',
          )}
        >
          {selected && <Check className="h-3.5 w-3.5" strokeWidth={3} />}
        </span>
      )}
      <Seat team={team} />
      <div className="flex min-w-0 flex-1 flex-col sm:flex-row sm:items-center sm:gap-4">
        <Who team={team} room={room} />
        <Balloons balloons={balloons} has={has} problems={problems} />
      </div>
    </>
  );
  const label = rowLabel(t, team);
  return (
    <li
      className={cn(
        'flex items-center gap-3 border-l-4 border-l-transparent pr-3',
        first && 'border-l-amber-400 bg-amber-50/60 dark:bg-amber-950/20',
        selected && 'bg-primary/5',
      )}
    >
      {onToggle ? (
        <button
          type="button"
          role="checkbox"
          aria-checked={selected ?? false}
          aria-label={label}
          onClick={onToggle}
          className="flex min-w-0 flex-1 items-center gap-3 py-2 pl-2.5 text-left"
        >
          {body}
        </button>
      ) : (
        <div className="flex min-w-0 flex-1 items-center gap-3 py-2 pl-2.5">
          {body}
        </div>
      )}
      {end}
    </li>
  );
}

/** "Seat C34, Team" or "Team, no seat": how a row is named to a reader. */
export function rowLabel(
  t: ReturnType<typeof useTranslation>['t'],
  team: Team | null,
): string {
  const name = team?.display_name ?? t('balloons.row.unknownTeam');
  return team?.seat
    ? t('balloons.row.label', { seat: team.seat, team: name })
    : t('balloons.row.labelNoSeat', { team: name });
}

/** One balloon on one line, for the desk and for fetching back. */
export function LineRow({
  team,
  problem,
  meta,
  end,
  alert,
}: {
  team: Team | null;
  problem: Problem | undefined;
  meta: ReactNode;
  end: ReactNode;
  alert?: boolean;
}) {
  return (
    <li
      className={cn(
        'flex items-center gap-3 py-2 pl-3 pr-2',
        alert && 'bg-amber-50 dark:bg-amber-950/30',
      )}
    >
      {problem ? (
        <BalloonDot problem={problem} />
      ) : (
        <span
          aria-hidden
          className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full border-2 border-dashed text-xs text-muted-foreground"
        >
          ?
        </span>
      )}
      <Seat team={team} />
      <div className="min-w-0 flex-1">
        <Who team={team} room />
        <p className="truncate text-xs text-muted-foreground">{meta}</p>
      </div>
      <div className="flex shrink-0 items-center gap-1">{end}</div>
    </li>
  );
}

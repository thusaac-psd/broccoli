import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { Check } from 'lucide-react';
import type { ReactNode } from 'react';

import { minutesSince, waitTone } from '../lib/board';
import type { Balloon, Problem, Team } from '../types';
import { BalloonDot, useColorName } from './BalloonChip';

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

/**
 * Where to walk: the seat, large, and the room under it. A list of one room
 * (`room` off) names a room only for a team that has none.
 */
function Place({ team, room }: { team: Team | null; room: boolean }) {
  const { t } = useTranslation();
  const where = room
    ? team?.room
    : team && !team.room
      ? t('balloons.row.noRoom')
      : null;
  return (
    <div className="w-20 shrink-0 wrap-anywhere">
      <p
        className={cn(
          'leading-tight tabular-nums',
          team?.seat
            ? 'text-lg font-bold'
            : 'text-sm font-medium text-muted-foreground',
        )}
      >
        {team?.seat ?? t('balloons.row.noSeat')}
      </p>
      {where && (
        <p className="text-xs leading-tight text-muted-foreground">{where}</p>
      )}
    </div>
  );
}

function TeamName({ team }: { team: Team | null }) {
  const { t } = useTranslation();
  const name = team?.display_name ?? t('balloons.row.unknownTeam');
  return (
    <p
      className="truncate text-sm font-medium lg:w-56 lg:shrink-0"
      title={name}
    >
      {name}
    </p>
  );
}

/** The problems of `has` the contest still holds. */
function ownedOf(has: number[], problems: Map<number, Problem>): Problem[] {
  return has
    .map((id) => problems.get(id))
    .filter((p): p is Problem => p !== undefined);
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
  const owned = ownedOf(has, problems);
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-1 max-lg:mt-1">
      {balloons.map((b) => {
        const problem = problems.get(b.problem_id);
        if (!problem) return null;
        return (
          <BalloonDot
            key={b.problem_id}
            problem={problem}
            first={b.first_solve}
          />
        );
      })}
      {owned.length > 0 && (
        <span
          role="img"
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

/**
 * What a row's checkbox says: a checkbox reads out its label alone, so the
 * label names the room, the balloons, a first solve and what the team has.
 */
function useCheckLabel() {
  const { t } = useTranslation();
  const format = useFormat();
  const colorName = useColorName();
  return (
    team: Team | null,
    balloons: Balloon[],
    has: number[],
    problems: Map<number, Problem>,
  ): string => {
    const owned = ownedOf(has, problems);
    const details = balloons.flatMap((b) => {
      const problem = problems.get(b.problem_id);
      if (!problem) return [];
      const color = colorName(problem);
      const { label } = problem;
      return [
        color
          ? t('balloons.dot.label', { label, color })
          : t('balloons.dot.labelNoColor', { label }),
        ...(b.first_solve ? [t('balloons.row.firstSolve', { label })] : []),
      ];
    });
    if (owned.length > 0) {
      const labels = format.list(owned.map((p) => p.label));
      details.push(t('balloons.row.has', { labels }));
    }
    return format.list([
      ...(team?.room ? [team.room] : []),
      rowLabel(t, team),
      ...details,
    ]);
  };
}

interface TeamRowProps {
  team: Team | null;
  balloons: Balloon[];
  has: number[];
  problems: Map<number, Problem>;
  /** Show the room under the seat: the list spans rooms. */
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
  const checkLabel = useCheckLabel();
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
      <Place team={team} room={room} />
      <div className="min-w-0 flex-1 lg:flex lg:items-center lg:gap-4">
        <TeamName team={team} />
        <Balloons balloons={balloons} has={has} problems={problems} />
      </div>
    </>
  );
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
          aria-label={checkLabel(team, balloons, has, problems)}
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

/**
 * One balloon on one line, for the desk and for fetching back. Its color is
 * named in words: two colors on a phone may look alike.
 */
export function LineRow({
  team,
  problem,
  first = false,
  note,
  meta,
  end,
  alert,
}: {
  team: Team | null;
  problem: Problem | null;
  first?: boolean;
  /** Why the row is here, above who has the balloon. */
  note?: string | null;
  meta: string;
  end: ReactNode;
  alert?: boolean;
}) {
  const colorName = useColorName();
  const color = problem && colorName(problem);
  return (
    <li
      className={cn(
        'flex items-center gap-3 py-2 pl-3 pr-2',
        alert && 'bg-amber-50 dark:bg-amber-950/30',
      )}
    >
      {problem ? (
        <BalloonDot problem={problem} first={first} />
      ) : (
        <span
          aria-hidden
          className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full border-2 border-dashed text-xs text-muted-foreground"
        >
          ?
        </span>
      )}
      <Place team={team} room />
      <div className="min-w-0 flex-1">
        <TeamName team={team} />
        <p className="text-xs text-muted-foreground">
          {[
            // Its title names a problem that has no label left.
            problem && !problem.label ? problem.title : null,
            color,
            note ?? meta,
          ]
            .filter((part) => !!part)
            .join(' · ')}
        </p>
        {note && <p className="text-xs text-muted-foreground">{meta}</p>}
      </div>
      <div className="flex shrink-0 items-center gap-1">{end}</div>
    </li>
  );
}

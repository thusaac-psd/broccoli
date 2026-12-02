import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Check, Clock, Lock, Star, Undo2 } from 'lucide-react';
import type { ReactNode } from 'react';

import type { TeamCard as Card } from '../lib/board';
import type { Problem } from '../types';
import { BalloonDot, useColorName } from './BalloonChip';

/** Minutes a balloon may wait before its card asks for attention. */
const WAIT_WARN_MINUTES = 5;
const WAIT_LATE_MINUTES = 10;

interface Props {
  card: Card;
  problems: Map<number, Problem>;
  /** Problems the team has a balloon for already. */
  has: number[];
  /** The server's clock, epoch seconds. */
  now: number;
  /** What the runner can do with the card. */
  actions?: ReactNode;
  /** A line under the balloons, e.g. who holds them. */
  note?: ReactNode;
  held?: boolean;
}

/** Whole minutes from `since` to `now`, both epoch seconds. */
export function minutesSince(since: number | null, now: number): number {
  if (since === null) return 0;
  return Math.max(0, Math.floor((now - since) / 60));
}

/**
 * One team's balloons, as a runner reads them walking the room: the seat
 * first and largest, then who, then which balloons, then what to do.
 */
export function TeamCard({
  card,
  problems,
  has,
  now,
  actions,
  note,
  held,
}: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  const colorName = useColorName();
  const team = card.team;
  const waited = minutesSince(card.oldest, now);
  const firsts = card.balloons.filter((b) => b.first_solve);
  const owned = has
    .map((id) => problems.get(id))
    .filter((p): p is Problem => p !== undefined);

  return (
    <article
      className={cn(
        'flex flex-col gap-3 rounded-xl border bg-card p-4 shadow-sm',
        firsts.length > 0 && 'border-amber-400 ring-1 ring-amber-300/60',
        held && 'opacity-80',
      )}
      aria-label={t('balloons.card.label', {
        seat: team?.seat ?? t('balloons.card.noSeat'),
        team: team?.display_name ?? '',
      })}
    >
      <header className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          {team?.seat ? (
            <p className="text-3xl font-bold leading-none tracking-tight tabular-nums">
              {team.seat}
            </p>
          ) : (
            <p className="text-sm font-medium text-amber-700 dark:text-amber-400">
              {t('balloons.card.noSeat')}
            </p>
          )}
          <p className="mt-1.5 truncate text-sm font-medium">
            {team?.display_name ?? t('balloons.card.unknownTeam')}
            {team && team.display_name !== team.username && (
              <span className="ml-1.5 font-normal text-muted-foreground">
                {team.username}
              </span>
            )}
          </p>
        </div>
        <div className="flex shrink-0 flex-col items-end gap-1 text-xs">
          {team?.room && (
            <span className="rounded-md bg-muted px-2 py-0.5 font-medium">
              {team.room}
            </span>
          )}
          {held ? (
            <span className="inline-flex items-center gap-1 text-muted-foreground">
              <Lock className="h-3 w-3" aria-hidden />
              {t('balloons.card.held')}
            </span>
          ) : (
            <span
              className={cn(
                'inline-flex items-center gap-1 tabular-nums text-muted-foreground',
                waited >= WAIT_WARN_MINUTES &&
                  'font-medium text-amber-700 dark:text-amber-400',
                waited >= WAIT_LATE_MINUTES && 'text-red-600 dark:text-red-400',
              )}
            >
              <Clock className="h-3 w-3" aria-hidden />
              {t('balloons.card.waited', { minutes: String(waited) })}
            </span>
          )}
        </div>
      </header>

      <ul className="flex flex-wrap gap-2">
        {card.balloons.map((balloon) => {
          const problem = problems.get(balloon.problem_id);
          if (!problem) return null;
          const name = colorName(problem);
          return (
            <li
              key={balloon.problem_id}
              className="flex items-center gap-2 rounded-full bg-muted/60 py-1 pl-1 pr-3"
            >
              <BalloonDot problem={problem} />
              <span className="text-sm font-medium">
                {name ?? t('balloons.card.noColor')}
              </span>
              {balloon.first_solve && (
                <Star
                  className="h-4 w-4 fill-amber-400 text-amber-500"
                  aria-label={t('balloons.card.firstSolveShort')}
                />
              )}
            </li>
          );
        })}
      </ul>

      {firsts.length > 0 && (
        <p className="flex items-center gap-1.5 rounded-md bg-amber-50 px-2.5 py-1.5 text-xs font-medium text-amber-900 dark:bg-amber-950/40 dark:text-amber-200">
          <Star
            className="h-3.5 w-3.5 fill-amber-400 text-amber-500"
            aria-hidden
          />
          {t('balloons.card.firstSolve', {
            problems: format.list(
              firsts.map((b) => problems.get(b.problem_id)?.label ?? ''),
            ),
          })}
        </p>
      )}

      {owned.length > 0 && (
        <div className="flex items-center gap-1.5 text-xs text-muted-foreground">
          <span>{t('balloons.card.has')}</span>
          <span className="flex flex-wrap gap-1">
            {owned.map((p) => (
              <BalloonDot key={p.problem_id} problem={p} size="sm" />
            ))}
          </span>
        </div>
      )}

      {note && <div className="text-xs text-muted-foreground">{note}</div>}
      {actions && <div className="flex flex-wrap gap-2">{actions}</div>}
    </article>
  );
}

interface ActionProps {
  onClick: () => void;
  disabled?: boolean;
}

export function TakeButton({ onClick, disabled }: ActionProps) {
  const { t } = useTranslation();
  return (
    <Button
      className="h-11 flex-1 text-base"
      onClick={onClick}
      disabled={disabled}
    >
      {t('balloons.action.take')}
    </Button>
  );
}

export function DeliverButton({ onClick, disabled }: ActionProps) {
  const { t } = useTranslation();
  return (
    <Button
      className="h-11 flex-1 bg-emerald-600 text-base text-white hover:bg-emerald-700"
      onClick={onClick}
      disabled={disabled}
    >
      <Check className="mr-1.5 h-5 w-5" aria-hidden />
      {t('balloons.action.delivered')}
    </Button>
  );
}

export function GiveBackButton({ onClick, disabled }: ActionProps) {
  const { t } = useTranslation();
  return (
    <Button
      variant="outline"
      className="h-11"
      onClick={onClick}
      disabled={disabled}
    >
      <Undo2 className="mr-1.5 h-4 w-4" aria-hidden />
      {t('balloons.action.giveBack')}
    </Button>
  );
}

import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { useCallback } from 'react';

import { scoreText } from '../cells.ts';
import { contestTime } from '../clock.ts';
import type { BoardFeed } from '../feed/types.ts';
import { contextOf, type Moment, type MomentKind } from './moments.ts';

const DOT: Record<MomentKind, string> = {
  'first-solve': 'bg-emerald-500',
  'new-leader': 'bg-amber-400',
  'freeze-soon': 'bg-sky-500',
  'about-to-pass': 'bg-violet-500',
  judging: 'bg-slate-400',
  submitted: 'bg-slate-400',
  'many-tries': 'bg-red-500',
};

/** A moment in one line, in the reader's language. */
export function useMomentText(): (moment: Moment) => string {
  const { t } = useTranslation();
  return useCallback(
    (moment: Moment) => {
      const team = moment.team?.name ?? '';
      const problem = moment.problem ?? '';
      switch (moment.kind) {
        case 'first-solve':
          return t('studio.moments.firstSolve', { team, problem });
        case 'new-leader':
          return t('studio.moments.newLeader', { team });
        case 'freeze-soon':
          return t('studio.moments.freezeSoon', {
            minutes: moment.minutes ?? 0,
          });
        case 'about-to-pass':
          return t('studio.moments.aboutToPass', {
            team,
            problem,
            other: moment.passes ?? '',
          });
        case 'judging':
          return t('studio.moments.judging', { team, problem });
        case 'submitted':
          return t('studio.moments.submitted', { team, problem });
        case 'many-tries':
          return t('studio.moments.manyTries', {
            team,
            problem,
            tries: moment.tries ?? 0,
          });
        default:
          return moment.kind satisfies never;
      }
    },
    [t],
  );
}

/**
 * A moment's facts in one line, in the reader's language: when, the team's
 * place and the gap to the team above, how the problem goes for everyone.
 */
export function useMomentDetail(
  board: BoardFeed | null,
): (moment: Moment) => string {
  const { t } = useTranslation();
  return (moment) => {
    const context = contextOf(moment, board);
    const parts: string[] = [];
    if (context.atSeconds !== undefined) {
      parts.push(contestTime(context.atSeconds));
    }
    if (context.rank !== undefined) {
      parts.push(t('studio.moments.context.rank', { rank: context.rank }));
    }
    if (context.above) {
      const { name, gap } = context.above;
      parts.push(
        gap.by === 'points'
          ? t('studio.moments.context.pointsBehind', {
              count: scoreText(gap.count),
              team: name,
            })
          : gap.by === 'problems'
            ? t('studio.moments.context.problemsBehind', {
                count: gap.count,
                team: name,
              })
            : t('studio.moments.context.minutesBehind', {
                count: gap.count,
                team: name,
              }),
      );
    }
    if (context.problem) {
      const { scored, ...problem } = context.problem;
      parts.push(
        scored
          ? t('studio.moments.context.problemScored', problem)
          : t('studio.moments.context.problem', problem),
      );
    }
    return parts.join(' · ');
  };
}

/**
 * The moments worth a cut now, best first; picking one hands it to
 * `onPick`. `label` names the list and what a pick does. While `stale`, the
 * board behind the list is not updating, so the list dims and says so.
 * `topKey` is the key that picks the first moment, shown on its row.
 * `shotName` names the shot a pick readies.
 */
export function MomentList({
  moments,
  label,
  pickLabel,
  onPick,
  stale = false,
  topKey,
  shotName,
  detail,
  className,
}: {
  moments: Moment[];
  label: string;
  pickLabel: (text: string) => string;
  onPick: (moment: Moment) => void;
  stale?: boolean;
  topKey?: string;
  /** The shot a pick readies, named on each row, so a pick never surprises. */
  shotName?: (moment: Moment) => string;
  /** A second line of facts under each moment (`useMomentDetail`). */
  detail?: (moment: Moment) => string;
  className?: string;
}) {
  const { t } = useTranslation();
  const text = useMomentText();
  const note = stale ? (
    <p
      className="rounded-md bg-amber-500/15 px-3 py-1.5 text-xs text-amber-700 dark:text-amber-300"
      role="status"
      data-testid="moments-stale"
    >
      {t('studio.moments.stale')}
    </p>
  ) : null;
  if (moments.length === 0) {
    return (
      <div className="flex flex-col gap-2">
        {note}
        <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
          {t('studio.moments.none')}
        </p>
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      {note}
      <ul
        className={cn(
          'divide-y overflow-y-auto rounded-md border transition-opacity',
          stale && 'opacity-50',
          className,
        )}
        aria-label={label}
        data-testid="moments"
        data-stale={stale || undefined}
      >
        {moments.map((moment, index) => {
          const line = text(moment);
          return (
            <li key={moment.id} data-kind={moment.kind}>
              <button
                type="button"
                aria-label={pickLabel(line)}
                onClick={() => onPick(moment)}
                className="flex w-full items-center gap-2 px-3 py-2 text-left text-sm hover:bg-accent/60"
              >
                <span
                  className={cn(
                    'size-2 shrink-0 rounded-full',
                    DOT[moment.kind],
                  )}
                  aria-hidden
                />
                {detail ? (
                  <span className="flex min-w-0 flex-1 flex-col">
                    <span className="truncate">{line}</span>
                    <span className="truncate text-xs text-muted-foreground">
                      {detail(moment)}
                    </span>
                  </span>
                ) : (
                  <span className="min-w-0 flex-1 truncate">{line}</span>
                )}
                {!detail && moment.team?.rank !== undefined ? (
                  <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
                    {t('studio.moments.rank', { rank: moment.team.rank })}
                  </span>
                ) : null}
                {shotName ? (
                  <span className="shrink-0 text-xs text-muted-foreground">
                    {shotName(moment)}
                  </span>
                ) : null}
                {index === 0 && topKey ? (
                  <kbd className="shrink-0 rounded border px-1 font-mono text-xs text-muted-foreground">
                    {topKey}
                  </kbd>
                ) : null}
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

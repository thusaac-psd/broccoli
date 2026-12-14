import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';

import type { Moment, MomentKind } from './moments.ts';

const DOT: Record<MomentKind, string> = {
  'first-solve': 'bg-emerald-500',
  'new-leader': 'bg-amber-400',
  'freeze-soon': 'bg-sky-500',
  'about-to-pass': 'bg-violet-500',
  'many-tries': 'bg-red-500',
};

/** A moment in one line, in the reader's language. */
export function useMomentText(): (moment: Moment) => string {
  const { t } = useTranslation();
  return (moment) => {
    const team = moment.team?.name ?? '';
    const problem = moment.problem ?? '';
    switch (moment.kind) {
      case 'first-solve':
        return t('studio.moments.firstSolve', { team, problem });
      case 'new-leader':
        return t('studio.moments.newLeader', { team });
      case 'freeze-soon':
        return t('studio.moments.freezeSoon', { minutes: moment.minutes ?? 0 });
      case 'about-to-pass':
        return t('studio.moments.aboutToPass', {
          team,
          problem,
          other: moment.passes ?? '',
        });
      case 'many-tries':
        return t('studio.moments.manyTries', {
          team,
          problem,
          tries: moment.tries ?? 0,
        });
      default:
        return moment.kind satisfies never;
    }
  };
}

/**
 * The moments worth a cut now, best first; picking one hands it to
 * `onPick`. `label` names the list and what a pick does.
 */
export function MomentList({
  moments,
  label,
  pickLabel,
  onPick,
  className,
}: {
  moments: Moment[];
  label: string;
  pickLabel: (text: string) => string;
  onPick: (moment: Moment) => void;
  className?: string;
}) {
  const { t } = useTranslation();
  const text = useMomentText();
  if (moments.length === 0) {
    return (
      <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
        {t('studio.moments.none')}
      </p>
    );
  }
  return (
    <ul
      className={cn('divide-y overflow-y-auto rounded-md border', className)}
      aria-label={label}
      data-testid="moments"
    >
      {moments.map((moment) => {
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
                className={cn('size-2 shrink-0 rounded-full', DOT[moment.kind])}
                aria-hidden
              />
              <span className="min-w-0 flex-1 truncate">{line}</span>
              {moment.team?.rank !== undefined ? (
                <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
                  {t('studio.moments.rank', { rank: moment.team.rank })}
                </span>
              ) : null}
            </button>
          </li>
        );
      })}
    </ul>
  );
}

import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { useMemo } from 'react';

import { type RunLook, runLook } from '../cells.ts';
import { contestTime } from '../clock.ts';
import type { FeedRun, RunFeed } from '../feed/types.ts';

/** How a run's verdict reads on the console: coloured text, no fill. */
const VERDICT: Record<RunLook['kind'], string> = {
  first: 'text-emerald-600 dark:text-emerald-400 font-semibold',
  ok: 'text-emerald-600 dark:text-emerald-400',
  part: 'text-amber-600 dark:text-amber-400',
  no: 'text-red-600 dark:text-red-400',
  wait: 'text-muted-foreground',
  judging: 'text-sky-600 dark:text-sky-400',
};

/**
 * The public run feed, newest first: a run's row puts its team's card in
 * preview, and a first solve has its own button for the first-solve card.
 */
export function RunsFeed({
  runs,
  onTeam,
  onFirstSolve,
}: {
  runs: RunFeed | null;
  /** A run's row: its team's card. */
  onTeam: (run: FeedRun) => void;
  /** A first solve's own button: its first-solve card. */
  onFirstSolve: (run: FeedRun) => void;
}) {
  const { t } = useTranslation();
  const newest = useMemo(
    () =>
      [...(runs?.runs ?? [])].sort(
        (a, b) => b.contest_seconds - a.contest_seconds || b.id - a.id,
      ),
    [runs],
  );
  if (newest.length === 0) {
    return (
      <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
        {t('studio.console.runs.none')}
      </p>
    );
  }
  const heldBack = runs?.held_back ?? false;
  return (
    <ul
      className="divide-y overflow-y-auto rounded-md border"
      aria-label={t('studio.console.runs.title')}
      data-testid="runs"
    >
      {newest.map((run) => {
        const look = runLook(run, heldBack);
        const verdict = look.score
          ? t('studio.screen.run.scored', { score: look.score })
          : t(`studio.screen.run.${look.says}`);
        return (
          <li key={run.id} className="flex items-center">
            <button
              type="button"
              className="flex min-w-0 flex-1 items-center gap-2 px-3 py-1.5 text-left text-sm hover:bg-accent/60"
              title={t('studio.console.runs.teamCard')}
              aria-label={t('studio.console.runs.show', {
                team: run.display_name,
                problem: run.label,
              })}
              onClick={() => onTeam(run)}
            >
              <span className="w-10 shrink-0 tabular-nums text-muted-foreground">
                {contestTime(run.contest_seconds)}
              </span>
              <span className="w-6 shrink-0 font-mono text-xs">
                {run.label}
              </span>
              <span className="min-w-0 flex-1 truncate">
                {run.display_name}
              </span>
              <span className={cn('shrink-0 text-xs', VERDICT[look.kind])}>
                {verdict}
              </span>
            </button>
            {run.first_solve && run.accepted ? (
              <button
                type="button"
                className="mr-2 shrink-0 rounded border px-1.5 py-0.5 text-xs hover:bg-accent"
                onClick={() => onFirstSolve(run)}
              >
                {t('studio.console.scenes.first-solve')}
              </button>
            ) : null}
          </li>
        );
      })}
    </ul>
  );
}

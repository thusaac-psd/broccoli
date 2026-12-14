import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useMemo } from 'react';

import { contestTime } from '../clock.ts';
import type { FeedRun, RunFeed } from '../feed/types.ts';
import { RunVerdict } from './RunVerdict.tsx';

/**
 * The public run feed, newest first: a run's row puts its team's card in
 * preview, a first solve has its own button for the first-solve card, and
 * any run can be pinned to stay on the ticker until it is let go.
 */
export function RunsFeed({
  runs,
  pinned,
  onPin,
  onTeam,
  onFirstSolve,
}: {
  runs: RunFeed | null;
  /** The run kept on the ticker, if any. */
  pinned: number | null;
  /** Keeps a run on the ticker, or (null) lets the pinned one go. */
  onPin: (run: number | null) => void;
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
  // The feed holds only the latest runs: a pin on one that has left it
  // keeps nothing on the ticker, so the director is told and can let it go.
  const gone =
    pinned !== null && !newest.some((run) => run.id === pinned) ? (
      <div
        role="status"
        className="flex items-center gap-2 rounded-md border border-amber-500/50 bg-amber-500/10 px-3 py-2 text-sm"
      >
        <span className="min-w-0 flex-1">
          {t('studio.console.runs.pinGone')}
        </span>
        <button
          type="button"
          className="shrink-0 rounded border px-2 py-0.5 text-xs hover:bg-accent"
          onClick={() => onPin(null)}
        >
          {t('studio.console.runs.unpin')}
        </button>
      </div>
    ) : null;
  if (newest.length === 0) {
    return (
      <div className="flex flex-col gap-2">
        {gone}
        <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
          {t('studio.console.runs.none')}
        </p>
      </div>
    );
  }
  const heldBack = runs?.held_back ?? false;
  const list = (
    <ul
      className="divide-y overflow-y-auto rounded-md border"
      aria-label={t('studio.console.runs.title')}
      data-testid="runs"
    >
      {newest.map((run) => {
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
              <RunVerdict
                run={run}
                heldBack={heldBack}
                className="shrink-0 text-xs"
              />
            </button>
            <button
              type="button"
              className={`mr-2 shrink-0 rounded border px-1.5 py-0.5 text-xs hover:bg-accent${
                run.id === pinned ? ' border-primary bg-primary/10' : ''
              }`}
              aria-pressed={run.id === pinned}
              aria-label={t('studio.console.runs.pinLabel', {
                team: run.display_name,
                problem: run.label,
              })}
              onClick={() => onPin(run.id === pinned ? null : run.id)}
            >
              {run.id === pinned
                ? t('studio.console.runs.pinned')
                : t('studio.console.runs.pin')}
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
  if (!gone) return list;
  return (
    <div className="flex min-h-0 flex-col gap-2">
      {gone}
      {list}
    </div>
  );
}

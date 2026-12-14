import { useTranslation } from '@broccoli/web-sdk/i18n';

import { contestTime } from '../clock.ts';
import type { BoardFeed, BoardRow, RunFeed } from '../feed/types.ts';

/** How far `row` is from `other` on the board, in the director's words. */
function gap(
  row: BoardRow,
  other: BoardRow,
  t: ReturnType<typeof useTranslation>['t'],
): string {
  const solved = (other.solved ?? 0) - (row.solved ?? 0);
  if (solved !== 0) {
    return t('studio.console.brief.problems', { count: Math.abs(solved) });
  }
  const minutes = Math.abs(
    (other.penalty_minutes ?? 0) - (row.penalty_minutes ?? 0),
  );
  return t('studio.console.brief.minutes', { count: minutes });
}

/**
 * What the director should know of the team in preview before taking it:
 * where it stands, how far from the teams either side, and its latest
 * runs. Everything comes from the public board and run feed.
 */
export function TeamBrief({
  board,
  runs,
  team,
}: {
  board: BoardFeed | null;
  runs: RunFeed | null;
  team: number;
}) {
  const { t } = useTranslation();
  const rows = board?.rows ?? [];
  const index = rows.findIndex((row) => row.user_id === team);
  const row = rows[index];
  if (!row) return null;
  const above = index > 0 ? rows[index - 1] : undefined;
  const below = rows[index + 1];
  const latest = (runs?.runs ?? [])
    .filter((run) => run.user_id === team)
    .sort((a, b) => b.contest_seconds - a.contest_seconds || b.id - a.id);
  const judging = latest.filter((run) => run.status === 'pending').length;

  return (
    <div
      className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-xs"
      data-testid="team-brief"
    >
      <span className="text-muted-foreground">
        {t('studio.console.brief.standing')}
      </span>
      <span className="truncate tabular-nums">
        {t('studio.console.brief.line', {
          rank: row.rank ?? '–',
          solved: row.solved ?? 0,
          penalty: row.penalty_minutes ?? 0,
        })}
      </span>
      {above ? (
        <>
          <span className="text-muted-foreground">
            {t('studio.console.brief.above')}
          </span>
          <span className="truncate">
            {above.display_name} · {gap(row, above, t)}
          </span>
        </>
      ) : null}
      {below ? (
        <>
          <span className="text-muted-foreground">
            {t('studio.console.brief.below')}
          </span>
          <span className="truncate">
            {below.display_name} · {gap(row, below, t)}
          </span>
        </>
      ) : null}
      <span className="text-muted-foreground">
        {t('studio.console.brief.runs')}
      </span>
      <span className="truncate tabular-nums">
        {latest.length === 0
          ? t('studio.console.brief.noRuns')
          : latest.slice(0, 4).map((run, i) => (
              <span key={run.id}>
                {i > 0 ? ' · ' : ''}
                <span className="font-mono">{run.label}</span>{' '}
                {contestTime(run.contest_seconds)}{' '}
                <span
                  className={
                    run.status === 'pending'
                      ? 'text-sky-600 dark:text-sky-400'
                      : run.accepted
                        ? 'text-emerald-600 dark:text-emerald-400'
                        : 'text-red-600 dark:text-red-400'
                  }
                >
                  {run.status === 'pending'
                    ? t('studio.console.brief.pending')
                    : run.accepted
                      ? t('studio.console.brief.yes')
                      : t('studio.console.brief.no')}
                </span>
              </span>
            ))}
        {judging > 0
          ? ` · ${t('studio.console.brief.judging', { count: judging })}`
          : ''}
      </span>
    </div>
  );
}

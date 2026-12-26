import { useTranslation } from '@broccoli/web-sdk/i18n';

import { runLook, scoreText } from '../cells.ts';
import { contestTime } from '../clock.ts';
import type { BoardFeed, RunFeed } from '../feed/types.ts';
import type { TeamRuns } from '../feed/use-screen-feed.ts';
import { useTeamRuns } from '../feed/use-team-runs.ts';
import { type Gap, gapTo, isScored, placeOf } from '../standing.ts';
import { runsOf } from './model.ts';
import { RunVerdict } from './RunVerdict.tsx';

/** How far `row` is from `other` on the board, in the director's words. */
function gapText(gap: Gap, t: ReturnType<typeof useTranslation>['t']): string {
  switch (gap.by) {
    case 'points':
      return t('studio.console.brief.points', { count: scoreText(gap.count) });
    case 'problems':
      return t('studio.console.brief.problems', { count: gap.count });
    case 'minutes':
      return t('studio.console.brief.minutes', { count: gap.count });
    default:
      return gap satisfies never;
  }
}

/**
 * What the director should know of the team in preview before taking it:
 * where it stands, how far from the teams either side, and its latest
 * runs. Everything comes from the public board and the team's public runs.
 */
export function TeamBrief({
  board,
  runs,
  teamRuns,
  team,
}: {
  board: BoardFeed | null;
  /** The contest's latest runs, which stand in until the team's own are
      read. */
  runs: RunFeed | null;
  teamRuns: TeamRuns;
  team: number;
}) {
  const { t } = useTranslation();
  const own = useTeamRuns(teamRuns, team, false);
  const rows = board?.rows ?? [];
  const index = rows.findIndex((row) => row.user_id === team);
  const row = rows[index];
  if (!row) return null;
  const above = index > 0 ? rows[index - 1] : undefined;
  const below = rows[index + 1];
  const history = own ?? runs;
  const latest = runsOf(history, team);
  const heldBack = history?.held_back ?? false;
  const judging = latest.filter(
    (run) => runLook(run, heldBack).kind === 'judging',
  ).length;
  const scored = board ? isScored(board) : false;
  const place = placeOf(row);

  return (
    <div
      className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-xs"
      data-testid="team-brief"
    >
      <span className="text-muted-foreground">
        {t('studio.console.brief.standing')}
      </span>
      <span className="truncate tabular-nums">
        {place === undefined
          ? t('studio.console.brief.noResult')
          : scored
            ? t('studio.console.brief.lineScored', {
                rank: place,
                score: scoreText(row.score ?? 0),
              })
            : t('studio.console.brief.line', {
                rank: place,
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
            {above.display_name} · {gapText(gapTo(row, above, scored), t)}
          </span>
        </>
      ) : null}
      {below ? (
        <>
          <span className="text-muted-foreground">
            {t('studio.console.brief.below')}
          </span>
          <span className="truncate">
            {below.display_name} · {gapText(gapTo(below, row, scored), t)}
          </span>
        </>
      ) : null}
      <span className="text-muted-foreground">
        {t('studio.console.brief.runs')}
      </span>
      <span className="truncate tabular-nums">
        {latest.length === 0
          ? own
            ? t('studio.console.brief.noRuns')
            : '–'
          : latest.slice(0, 4).map((run, i) => (
              <span key={run.id}>
                {i > 0 ? ' · ' : ''}
                <span className="font-mono">{run.label}</span>{' '}
                {contestTime(run.contest_seconds)}{' '}
                <RunVerdict run={run} heldBack={heldBack} />
              </span>
            ))}
        {judging > 0
          ? ` · ${t('studio.console.brief.judging', { count: judging })}`
          : ''}
      </span>
    </div>
  );
}

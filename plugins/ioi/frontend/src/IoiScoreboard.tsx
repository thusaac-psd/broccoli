import { serverNow } from '@broccoli/web-sdk/api';
import {
  allScoreboardRows,
  DisqualifiedRank,
  liveBoardPace,
  ScoreboardPager,
  type ScoreboardPaging,
  SEAT_PACE,
  useScoreboardExport,
  useScoreboardPaging,
} from '@broccoli/web-sdk/contest';
import {
  formatRelativeSeconds,
  readsAsNow,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useContestSlotContext } from '@broccoli/web-sdk/slot';
import { Label, QueryView, Switch, WithTooltip } from '@broccoli/web-sdk/ui';
import { cn, formatElapsed, getUserDisplayName } from '@broccoli/web-sdk/utils';
import { keepPreviousData } from '@tanstack/react-query';
import { useEffect, useMemo, useRef, useState } from 'react';

import { audienceKey, hasMedal, phaseKey } from './board-view';
import { NO_SCORE, scoreText } from './breakdown';
import { scoreboardTable } from './export-table';
import { useIoiApi } from './hooks/useIoiApi';
import { ioiKeys } from './query-keys';
import type {
  ProblemScore,
  ScoreboardEntry,
  ScoreboardResponse,
} from './types';

interface IoiScoreboardProps {
  contestId?: number;
}

const MEDAL_COLORS = ['#D4AF37', '#A8A8A8', '#CD7F32'] as const;

function scoreColor(score: number, maxPossible: number): string {
  if (maxPossible <= 0) return 'transparent';
  const frac = score / maxPossible;
  if (frac >= 1) return 'rgba(16, 185, 129, 0.25)';
  if (frac > 0) return `rgba(245, 158, 11, ${0.08 + frac * 0.17})`;
  return 'transparent';
}

function scoreBorderColor(score: number, maxPossible: number): string {
  if (maxPossible <= 0) return 'transparent';
  const frac = score / maxPossible;
  if (frac >= 1) return 'rgba(16, 185, 129, 0.5)';
  if (frac > 0) return 'rgba(245, 158, 11, 0.3)';
  return 'transparent';
}

function PhaseBar({ phase, live }: Pick<ScoreboardResponse, 'phase' | 'live'>) {
  const { t } = useTranslation();
  return (
    <div
      className={cn(
        // The dot carries the color; the text stays on the contrast-tuned
        // tokens.
        'flex items-center gap-2 py-2 px-4 rounded-md text-sm font-medium bg-muted text-foreground',
      )}
    >
      <span
        className={cn(
          'w-2 h-2 rounded-full',
          phase === 'before'
            ? 'bg-blue-500'
            : phase === 'during'
              ? 'bg-emerald-500'
              : 'bg-gray-500',
        )}
      />
      {t(phaseKey({ phase, live }))}
    </div>
  );
}

function PhaseBanner({
  type,
  live,
  onDismiss,
}: {
  type: 'started' | 'ended';
  /** Whether the board may still change. */
  live: boolean;
  onDismiss: () => void;
}) {
  const { t } = useTranslation();
  const isEnded = type === 'ended';
  return (
    <div
      className={cn(
        'flex items-center justify-between py-2 px-3.5 rounded-md mb-3 text-sm font-medium border',
        isEnded
          ? 'bg-amber-500/10 text-amber-700 border-amber-500/20'
          : 'bg-emerald-500/10 text-emerald-600 border-emerald-500/20',
      )}
    >
      <span>
        {isEnded
          ? live
            ? t('ioi.scoreboard.phaseChange.judging')
            : t('ioi.scoreboard.phaseChange.ended')
          : t('ioi.scoreboard.phaseChange.started')}
      </span>
      <WithTooltip content={t('ioi.scoreboard.phaseChange.dismiss')}>
        <button
          onClick={onDismiss}
          aria-label={t('ioi.scoreboard.phaseChange.dismiss')}
          className="border-none bg-transparent cursor-pointer opacity-50 text-inherit p-0 px-1 leading-none flex items-center"
        >
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <line x1="18" y1="6" x2="6" y2="18" />
            <line x1="6" y1="6" x2="18" y2="18" />
          </svg>
        </button>
      </WithTooltip>
    </div>
  );
}

function RankBadge({ rank, total_score }: ScoreboardEntry) {
  if (!hasMedal(rank, total_score)) {
    return (
      <span className="font-mono tabular-nums text-sm text-muted-foreground">
        {/* A board restricted to the viewer's own row carries no rank. */}
        {rank ?? NO_SCORE}
      </span>
    );
  }
  const color = MEDAL_COLORS[rank - 1];
  return (
    <span
      className="inline-flex items-center justify-center w-6 h-6 rounded-full text-white text-xs font-bold"
      style={{ background: color }}
    >
      {rank}
    </span>
  );
}

/**
 * A problem's cell: blank when the contestant has nothing judged on it, and
 * `NO_SCORE` in a row whose scores cannot be decided, which has no cells.
 */
function ScoreCell({ cell }: { cell: ProblemScore | undefined }) {
  if (!cell?.tried) {
    return (
      <td className="border-b border-border text-center text-sm text-muted-foreground">
        {cell ? null : NO_SCORE}
      </td>
    );
  }
  const { score, max_score: max } = cell;
  return (
    <td
      className="py-1.5 px-3 text-center border-b border-border relative"
      style={{ background: scoreColor(score, max) }}
    >
      <div
        className="absolute left-0 top-0 bottom-0 w-[3px]"
        style={{ background: scoreBorderColor(score, max) }}
      />
      <span
        className={cn(
          'font-mono tabular-nums text-sm',
          score > 0
            ? 'font-semibold text-foreground'
            : 'font-normal text-muted-foreground',
        )}
      >
        {scoreText(score)}
      </span>
    </td>
  );
}

// Mounted only on IOI contests: the slot declares `contest_type = "ioi"`.
/**
 * A little longer than the server keeps its shared copy of the board
 * (`shared.max_age_ms` in plugin.toml), so a read after a change sees it.
 */
const SHARED_BOARD_TURNOVER_MS = 2_500;

export function IoiScoreboard({ contestId }: IoiScoreboardProps) {
  const api = useIoiApi();
  const contest = useContestSlotContext()?.contest ?? null;
  const { t, locale } = useTranslation();
  const [autoRefresh, setAutoRefresh] = useState(true);
  const [phaseBanner, setPhaseBanner] = useState<'started' | 'ended' | null>(
    null,
  );
  const previousPhaseRef = useRef<string | null>(null);
  // eslint-disable-next-line no-restricted-properties -- see the tick below
  const [now, setNow] = useState(Date.now());

  const paging = useScoreboardPaging();
  // Hears that the board changed after a result, and reads the page it
  // shows then: at most once per the seat's board pace, after the server's
  // shared copy of the board has turned over, and at a moment spread over a
  // whole pace, so the seats of a busy contest read the board as evenly as
  // their polls would, never all at once. While it hears, the poll is only a
  // safety net (`liveBoardPace`, told whether the channel is live).
  const query = useLiveQuery<ScoreboardResponse>({
    queryKey: [...ioiKeys.scoreboard(contestId), paging.params],
    enabled: contestId !== undefined,
    queryFn: () => api.getScoreboard(contestId!, paging.params),
    placeholderData: keepPreviousData,
    retry: 2,
    // A board refreshes while the server says it may still change (`live`:
    // the contest runs or a submission is still being judged; one opened
    // before the start learns from the server that it has started), and
    // every board turns over when the contest's phase does
    // (`contestPollPace`).
    pace: (scoreboard, heard) => {
      if (!autoRefresh || scoreboard === undefined) return false;
      return liveBoardPace(
        contest,
        scoreboard.live,
        serverNow(),
        SEAT_PACE,
        heard,
      );
    },
    live: {
      channel: autoRefresh ? contestChannel(contestId) : null,
      // The contest itself changes the board too: a disqualification, a new
      // end or a pause.
      topics: ['ioi.board', 'contest'],
      invalidates: ioiKeys.scoreboard(contestId),
      spreadMs: SEAT_PACE.liveBoardPollMs,
      minIntervalMs: SEAT_PACE.liveBoardPollMs,
      minDelayMs: SHARED_BOARD_TURNOVER_MS,
      livePace: null,
    },
  });
  const { data: scoreboard, dataUpdatedAt } = query;
  // The page exports the whole board, fetched when asked, with the scores
  // as they are, not as the cells draw them.
  const hasRows =
    (scoreboard?.pagination.total ?? 0) > 0 || paging.query !== '';
  const exporter = useMemo(
    () =>
      contestId !== undefined && hasRows
        ? {
            table: async () => {
              const { body, rows } = await allScoreboardRows(
                (params) => api.getScoreboard(contestId, params),
                (page) => page.rankings,
              );
              return scoreboardTable(
                { problems: body.problems, rankings: rows },
                {
                  rank: t('ioi.export.rank'),
                  disqualified: t('contest.disqualification.short'),
                  username: t('ioi.export.username'),
                  displayName: t('ioi.export.displayName'),
                  totalScore: t('ioi.export.totalScore'),
                  totalTime: t('ioi.export.totalTime'),
                  score: (label) => t('ioi.export.score', { label }),
                },
              );
            },
          }
        : null,
    [api, contestId, hasRows, t],
  );
  useScoreboardExport(exporter);

  useEffect(() => {
    const currentPhase = scoreboard?.phase ?? null;
    const prevPhase = previousPhaseRef.current;
    previousPhaseRef.current = currentPhase;

    if (currentPhase && prevPhase && currentPhase !== prevPhase) {
      const banner =
        currentPhase === 'after'
          ? 'ended'
          : currentPhase === 'during'
            ? 'started'
            : null;
      if (banner) {
        setPhaseBanner(banner);
        const timer = setTimeout(() => setPhaseBanner(null), 10000);
        return () => clearTimeout(timer);
      }
    }
  }, [scoreboard?.phase]);

  useEffect(() => {
    if (!dataUpdatedAt) return;
    // `dataUpdatedAt` is stamped by this machine's clock, so its age is too.
    // eslint-disable-next-line no-restricted-properties
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [dataUpdatedAt]);

  // `now` ticks behind `dataUpdatedAt` right after a refetch; never read
  // that as a time in the future.
  const updatedOffset = Math.min(0, (dataUpdatedAt - now) / 1000);
  const updated = readsAsNow(updatedOffset)
    ? t('ioi.scoreboard.lastUpdatedNow')
    : t('ioi.scoreboard.lastUpdated', {
        when: formatRelativeSeconds(updatedOffset, locale),
      });

  return (
    <QueryView
      query={query}
      loading={
        <div className="p-6 text-center text-muted-foreground">
          {t('ioi.scoreboard.loading')}
        </div>
      }
      failure={t('ioi.scoreboard.loadError')}
    >
      {(scoreboard) => (
        <>
          {phaseBanner && (
            <PhaseBanner
              type={phaseBanner}
              live={scoreboard.live}
              onDismiss={() => setPhaseBanner(null)}
            />
          )}
          <Rankings
            scoreboard={scoreboard}
            paging={paging}
            loading={query.isPlaceholderData}
            updated={updated}
            autoRefresh={autoRefresh}
            setAutoRefresh={setAutoRefresh}
          />
        </>
      )}
    </QueryView>
  );
}

function Rankings({
  scoreboard,
  paging,
  loading,
  updated,
  autoRefresh,
  setAutoRefresh,
}: {
  scoreboard: ScoreboardResponse;
  paging: ScoreboardPaging;
  loading: boolean;
  updated: string;
  autoRefresh: boolean;
  setAutoRefresh: (on: boolean) => void;
}) {
  const { t } = useTranslation();
  const { phase, rankings } = scoreboard;
  const audience = audienceKey(scoreboard);
  const showTimeTiebreaker = scoreboard.scoreboard_tiebreaker !== 'equal_rank';

  // One column per contest problem, named as the contest labels it, when
  // the viewer's level shows per-problem scores.
  const columns = [...rankings, scoreboard.pinned].some(
    (r: ScoreboardEntry | null) => r?.problems?.length,
  )
    ? scoreboard.problems
    : [];
  const problemIds = columns.map((p) => p.problem_id);

  // A row without cells is shown against the problems' current maximums.
  const currentMaxTotal = Object.values(scoreboard.max_scores).reduce(
    (sum, v) => sum + v,
    0,
  );

  // The board never widens its container: a narrow screen scrolls the
  // table inside its border instead of clipping its last columns.
  return (
    <div className="min-w-0 max-w-full">
      <div className="flex items-center justify-between mb-3 flex-wrap gap-2">
        <PhaseBar phase={phase} live={scoreboard.live} />
        <div className="flex items-center gap-3">
          <span className="text-xs text-muted-foreground">{updated}</span>
          {phase === 'during' && (
            <Label className="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer font-normal">
              <Switch
                checked={autoRefresh}
                onCheckedChange={setAutoRefresh}
                aria-label={t('ioi.scoreboard.autoRefresh')}
              />
              {t('ioi.scoreboard.autoRefresh')}
            </Label>
          )}
        </div>
      </div>

      {audience && (
        <div className="py-1.5 px-3 mb-3 rounded text-xs text-muted-foreground bg-muted border border-border">
          {t(audience)}
        </div>
      )}

      <ScoreboardPager
        paging={paging}
        rows={rankings}
        body={scoreboard}
        loading={loading}
        userId={(entry) => entry.user_id}
        empty={
          <div className="py-12 text-center text-muted-foreground">
            {!scoreboard.full_board
              ? t('ioi.scoreboard.hidden')
              : phase === 'before'
                ? t('ioi.scoreboard.empty.before')
                : phase === 'during'
                  ? t('ioi.scoreboard.empty.during')
                  : t('ioi.scoreboard.empty.after')}
          </div>
        }
      >
        {(page) => (
          <div
            className="overflow-x-auto rounded-lg border border-border"
            // Scrolls sideways on a narrow screen: reachable by keyboard.
            tabIndex={0}
            role="region"
            aria-label={t('ioi.scoreboard.table')}
          >
            <table className="w-full border-collapse min-w-[500px]">
              <thead>
                <tr>
                  <th
                    className="py-2 px-3 text-center text-sm font-medium text-foreground/80 border-b border-border bg-muted whitespace-nowrap sticky z-[1]"
                    style={{ left: 0, width: 50 }}
                  >
                    {t('ioi.scoreboard.header.rank')}
                  </th>
                  <th
                    className="py-2 px-3 text-left text-sm font-medium text-foreground/80 border-b border-border bg-muted whitespace-nowrap sticky z-[1]"
                    style={{ left: 50 }}
                  >
                    {t('ioi.scoreboard.header.user')}
                  </th>
                  {columns.map(({ problem_id, label }) => (
                    <th
                      key={problem_id}
                      className="py-2 px-3 text-center text-sm font-medium text-foreground/80 border-b border-border bg-muted whitespace-nowrap"
                      style={{ width: 80 }}
                    >
                      {label}
                    </th>
                  ))}
                  {showTimeTiebreaker && (
                    <th
                      className="py-2 px-3 text-center text-sm font-medium text-foreground/80 border-b border-border bg-muted whitespace-nowrap"
                      style={{ width: 90 }}
                    >
                      {t('ioi.scoreboard.header.time')}
                    </th>
                  )}
                  <th
                    className="py-2 px-3 text-center text-sm font-medium text-foreground/80 border-b border-border bg-muted whitespace-nowrap"
                    style={{ width: 90 }}
                  >
                    {t('ioi.scoreboard.header.total')}
                  </th>
                </tr>
              </thead>
              <tbody>
                {page.pinned && (
                  <RankRow
                    key={`pinned-${page.pinned.user_id}`}
                    entry={page.pinned}
                    problemIds={problemIds}
                    currentMaxTotal={currentMaxTotal}
                    showTimeTiebreaker={showTimeTiebreaker}
                    viewer={page.viewerDescriptionId}
                    pinned
                  />
                )}
                {page.rows.map((entry) => (
                  <RankRow
                    key={entry.user_id}
                    entry={entry}
                    problemIds={problemIds}
                    currentMaxTotal={currentMaxTotal}
                    showTimeTiebreaker={showTimeTiebreaker}
                    viewer={
                      page.isViewer(entry)
                        ? page.viewerDescriptionId
                        : undefined
                    }
                  />
                ))}
              </tbody>
            </table>
          </div>
        )}
      </ScoreboardPager>
    </div>
  );
}

function RankRow({
  entry,
  problemIds,
  currentMaxTotal,
  showTimeTiebreaker,
  viewer,
  pinned = false,
}: {
  entry: ScoreboardEntry;
  problemIds: number[];
  currentMaxTotal: number;
  showTimeTiebreaker: boolean;
  /** The id of the "Your row" text, on the viewer's own row. */
  viewer?: string;
  /** Drawn above a page it is not on. */
  pinned?: boolean;
}) {
  // Each cell comes with the maximum its score was judged against, so a
  // result judged before the problem's subtasks changed keeps its colour.
  const cells = new Map(
    (entry.problems ?? []).map((cell) => [cell.problem_id, cell]),
  );
  const maxTotal =
    (entry.problems
      ? entry.problems.reduce((sum, cell) => sum + cell.max_score, 0)
      : currentMaxTotal) || 1;

  return (
    <tr
      aria-describedby={viewer}
      className={cn(
        'transition-colors duration-150',
        viewer && 'bg-primary/5',
        pinned && 'border-b-2 border-primary/30',
        // Shown but set apart: their results count for nothing.
        entry.disqualified && 'text-muted-foreground',
      )}
    >
      <td
        className="py-1.5 px-3 border-b border-border text-sm text-center sticky z-[1] bg-inherit"
        style={{ left: 0, width: 50 }}
      >
        {entry.disqualified ? (
          <DisqualifiedRank reason={entry.disqualified_reason} />
        ) : (
          <RankBadge {...entry} />
        )}
      </td>
      <td
        className="py-1.5 px-3 border-b border-border text-sm font-medium sticky z-[1] bg-inherit"
        style={{ left: 50 }}
        title={`${getUserDisplayName(entry)} (${entry.username})`}
      >
        {/* One line per team: a long name is cut, and the cell's tooltip
            holds it whole with the username. */}
        <span
          className={cn(
            'block max-w-[14rem] truncate sm:max-w-[18rem]',
            entry.disqualified && 'line-through',
          )}
        >
          {getUserDisplayName(entry)}
        </span>
      </td>
      {problemIds.map((pid) => (
        <ScoreCell key={pid} cell={cells.get(pid)} />
      ))}
      {showTimeTiebreaker && (
        <td className="py-1.5 px-3 text-center font-mono tabular-nums text-sm border-b border-border text-muted-foreground whitespace-nowrap">
          {entry.total_time_seconds === undefined
            ? NO_SCORE
            : formatElapsed(entry.total_time_seconds)}
        </td>
      )}
      {entry.total_score === undefined ? (
        <td className="py-1.5 px-3 text-center font-mono border-b border-border text-muted-foreground">
          {NO_SCORE}
        </td>
      ) : (
        <td
          className="py-1.5 px-3 text-center font-bold font-mono tabular-nums border-b border-border"
          style={{ background: scoreColor(entry.total_score, maxTotal) }}
        >
          {scoreText(entry.total_score)}
        </td>
      )}
    </tr>
  );
}

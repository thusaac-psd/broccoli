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
  formatDateTime,
  formatRelativeSeconds,
  readsAsNow,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useContestSlotContext } from '@broccoli/web-sdk/slot';
import {
  Button,
  Label,
  QueryView,
  Switch,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn, getUserDisplayName } from '@broccoli/web-sdk/utils';
import { keepPreviousData } from '@tanstack/react-query';
import { type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router';

import { exportLabel, standingsTable } from './export-table';
import { useIcpcApi } from './hooks/useIcpcApi';
import { useRankMotion } from './hooks/useRankMotion';
import { useRevealFinalBoard } from './hooks/useRevealFinalBoard';
import { presentationPath } from './results/links';
import { AttemptsDialog, type OpenCell, TeamDialog } from './TeamDialogs';
import type {
  NamedProblem,
  ProblemCell,
  ProblemStat,
  StandingsEntry,
  StandingsResponse,
} from './types';

interface IcpcScoreboardProps {
  contestId?: number;
}

// Inline lucide "lock" glyph - a real vector icon (no emoji), no extra dep so the
// plugin bundle stays self-contained.
function LockIcon({ className }: { className?: string }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      width="12"
      height="12"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      <rect width="18" height="11" x="3" y="11" rx="2" ry="2" />
      <path d="M7 11V7a5 5 0 0 1 10 0v4" />
    </svg>
  );
}

// Lucide's "refresh-cw", inline for the same reason.
function RefreshIcon({ className }: { className?: string }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      width="14"
      height="14"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      <path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8" />
      <path d="M21 3v5h-5" />
      <path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16" />
      <path d="M8 16H3v5" />
    </svg>
  );
}

function PhaseBar({ phase, frozen }: { phase: string; frozen?: boolean }) {
  const { t } = useTranslation();
  // A frozen board says so first. "In progress" adds nothing to it; that the
  // contest is over does, since the board is then not the final one.
  if (frozen) {
    return (
      <div className="flex items-center gap-2 py-2 px-4 rounded-md text-sm font-medium bg-muted text-foreground">
        <LockIcon />
        {phase === 'after'
          ? t('icpc.scoreboard.frozenAfter')
          : t('icpc.scoreboard.frozen')}
      </div>
    );
  }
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
      {phase === 'before'
        ? t('icpc.scoreboard.phase.before')
        : phase === 'during'
          ? t('icpc.scoreboard.phase.during')
          : t('icpc.scoreboard.phase.after')}
    </div>
  );
}

/**
 * A team's rank. The first three stand out, in no medal's colour: the board
 * does not know how many medals of each kind the contest awards. A team that
 * has solved nothing leads nobody, whatever rank it shares.
 */
function RankBadge({ rank, solved }: { rank: number | null; solved: number }) {
  // A board restricted to the viewer's own row carries no rank.
  if (rank === null) {
    return <span className="text-sm text-muted-foreground">—</span>;
  }
  if (rank > 3 || solved === 0) {
    return (
      <span className="font-mono tabular-nums text-sm text-muted-foreground">
        {rank}
      </span>
    );
  }
  return (
    <span className="inline-flex h-6 w-6 items-center justify-center rounded-full bg-foreground/10 text-xs font-bold tabular-nums text-foreground">
      {rank}
    </span>
  );
}

/**
 * A cell's contents as a button that opens its tries, when the viewer may
 * open them (`onOpen`); otherwise as they are.
 */
function CellOpener({
  onOpen,
  label,
  children,
}: {
  onOpen?: () => void;
  label: string;
  children: ReactNode;
}) {
  if (!onOpen) return <>{children}</>;
  return (
    <button
      type="button"
      onClick={onOpen}
      aria-label={label}
      className="-mx-1 -my-1.5 block w-[calc(100%+0.5rem)] px-1 py-1.5 hover:bg-foreground/5 focus-visible:outline-2 focus-visible:outline-ring"
    >
      {children}
    </button>
  );
}

/** A problem's first solve: solid, so it stands apart on a projector too. */
const FIRST_SOLVE = 'bg-emerald-700 text-white';

function ProblemCellView({
  cell,
  onOpen,
  openLabel,
}: {
  cell: ProblemCell | undefined;
  /** Opens the cell's tries; absent when the viewer may not open them. */
  onOpen?: () => void;
  openLabel: string;
}) {
  const { t } = useTranslation();
  if (!cell) {
    // No attempts
    return (
      <td className="py-1.5 px-1 text-center border-b border-border">
        <span className="text-xs text-muted-foreground">&mdash;</span>
      </td>
    );
  }

  if (cell.solved) {
    return (
      <td
        className={cn(
          'py-1.5 px-1 text-center border-b border-border',
          cell.first_solve ? FIRST_SOLVE : 'bg-emerald-500/10',
        )}
        title={cell.first_solve ? t('icpc.scoreboard.firstSolve') : undefined}
      >
        <CellOpener onOpen={onOpen} label={openLabel}>
          <div
            className={cn(
              'font-mono text-sm leading-tight',
              cell.first_solve
                ? 'font-bold'
                : 'font-semibold text-emerald-700 dark:text-emerald-400',
            )}
          >
            {cell.attempts > 0 ? `+${cell.attempts}` : '+'}
          </div>
          <div
            className={cn(
              'font-mono text-xs',
              !cell.first_solve && 'text-muted-foreground',
            )}
          >
            {cell.time}
          </div>
          {cell.first_solve && (
            <span className="sr-only">{t('icpc.scoreboard.firstSolve')}</span>
          )}
        </CellOpener>
      </td>
    );
  }

  // Pending: submissions during the freeze, verdict hidden. Two lines like the
  // solved cell - "?" on top, then the pre-freeze wrong attempts and the frozen
  // count below: "-3 (4)" (3 wrong before, 4 pending during), or "(4)" if none.
  if (cell.pending && cell.pending > 0) {
    return (
      <td className="py-1.5 px-1 text-center border-b border-border bg-amber-500/10">
        <CellOpener onOpen={onOpen} label={openLabel}>
          <div className="font-mono text-sm font-bold text-amber-800 dark:text-amber-400 leading-tight">
            ?
          </div>
          <div className="whitespace-nowrap font-mono text-xs text-muted-foreground leading-tight">
            {cell.attempts > 0 && (
              <span className="text-destructive">-{cell.attempts} </span>
            )}
            ({cell.pending})
          </div>
        </CellOpener>
      </td>
    );
  }

  // Attempted but unsolved
  return (
    <td className="py-1.5 px-1 text-center border-b border-border bg-red-500/8">
      <CellOpener onOpen={onOpen} label={openLabel}>
        <div className="font-mono text-sm font-semibold text-destructive leading-tight">
          -{cell.attempts}
        </div>
      </CellOpener>
    </td>
  );
}

// Mounted only on ICPC contests: the slot declares `contest_type = "icpc"`.
/**
 * A little longer than the server keeps its shared copy of the board
 * (`shared.max_age_ms` in plugin.toml), so a read after a change sees it.
 */
const SHARED_BOARD_TURNOVER_MS = 2_500;

export function IcpcScoreboard({ contestId }: IcpcScoreboardProps) {
  const api = useIcpcApi();
  const contest = useContestSlotContext()?.contest ?? null;
  const { t, locale } = useTranslation();
  const [autoRefresh, setAutoRefresh] = useState(true);
  // eslint-disable-next-line no-restricted-properties -- see the tick below
  const [now, setNow] = useState(Date.now());

  const paging = useScoreboardPaging();
  // Hears that the board changed after a result, and reads the page it
  // shows then: at most once per the seat's board pace, after the server's
  // shared copy of the board has turned over, and at a moment spread over a
  // whole pace, so the seats of a busy contest read the board as evenly as
  // their polls would, never all at once. While it hears, the poll is only a
  // safety net (`liveBoardPace`, told whether the channel is live).
  const query = useLiveQuery<StandingsResponse>({
    queryKey: ['icpc-standings', contestId, paging.params],
    enabled: contestId !== undefined,
    queryFn: () => api.getStandings(contestId!, paging.params),
    placeholderData: keepPreviousData,
    retry: 2,
    pace: (d, heard) => {
      // A board refreshes while the server says it may still change
      // (`live`: the contest runs, a submission is still being judged, or a
      // frozen board awaits its reveal, so the reveal reaches viewers who
      // leave the tab open); every board also turns over when the contest's
      // phase does (`contestPollPace`).
      if (!autoRefresh || d === undefined) return false;
      return liveBoardPace(contest, d.live, serverNow(), SEAT_PACE, heard);
    },
    live: {
      channel: autoRefresh ? contestChannel(contestId) : null,
      // The contest itself changes the board too: a disqualification, a new
      // end or a pause.
      topics: ['icpc.board', 'contest'],
      invalidates: ['icpc-standings', contestId],
      spreadMs: SEAT_PACE.liveBoardPollMs,
      minIntervalMs: SEAT_PACE.liveBoardPollMs,
      minDelayMs: SHARED_BOARD_TURNOVER_MS,
      livePace: null,
    },
  });
  const { data: standings, dataUpdatedAt, refetch } = query;
  // The page exports the whole board, fetched when asked, with the values
  // as they are, not as the cells draw them.
  const liveLabel = standings
    ? exportLabel(standings, t('icpc.export.live'))
    : undefined;
  const hasRows = (standings?.pagination.total ?? 0) > 0 || paging.query !== '';
  const exporter = useMemo(
    () =>
      contestId !== undefined && hasRows
        ? {
            label: liveLabel,
            table: async () => {
              const { body, rows } = await allScoreboardRows(
                (params) => api.getStandings(contestId, params),
                (page) => page.rows,
              );
              return standingsTable(
                { problem_labels: body.problem_labels, rows },
                {
                  rank: t('icpc.export.rank'),
                  disqualified: t('contest.disqualification.short'),
                  username: t('icpc.export.username'),
                  displayName: t('icpc.export.displayName'),
                  organization: t('icpc.export.organization'),
                  members: t('icpc.export.members'),
                  solved: t('icpc.export.solved'),
                  penalty: t('icpc.export.penalty'),
                  attempts: (label) => t('icpc.export.attempts', { label }),
                  time: (label) => t('icpc.export.time', { label }),
                },
              );
            },
          }
        : null,
    [api, contestId, hasRows, liveLabel, t],
  );
  useScoreboardExport(exporter);

  const [handleReveal, confirmDialog] = useRevealFinalBoard(contestId, refetch);

  const hasData = dataUpdatedAt > 0;
  useEffect(() => {
    if (!hasData) return;
    // `dataUpdatedAt` is stamped by this machine's clock, so its age is too.
    // eslint-disable-next-line no-restricted-properties
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [hasData]);

  // `now` ticks behind `dataUpdatedAt` right after a refetch; never read
  // that as a time in the future.
  const updatedOffset = Math.min(0, (dataUpdatedAt - now) / 1000);
  const updated = readsAsNow(updatedOffset)
    ? t('icpc.scoreboard.lastUpdatedNow')
    : t('icpc.scoreboard.lastUpdated', {
        when: formatRelativeSeconds(updatedOffset, locale),
      });

  return (
    <QueryView
      query={query}
      loading={
        <div className="p-6 text-center text-muted-foreground">
          {t('icpc.scoreboard.loading')}
        </div>
      }
      failure={t('icpc.scoreboard.loadError')}
    >
      {(standings) => (
        <Standings
          standings={standings}
          paging={paging}
          loading={query.isPlaceholderData}
          updated={updated}
          autoRefresh={autoRefresh}
          setAutoRefresh={setAutoRefresh}
          refresh={() => void refetch()}
          refreshing={query.isFetching}
          onReveal={handleReveal}
          confirmDialog={confirmDialog}
          contestId={contestId}
        />
      )}
    </QueryView>
  );
}

function Standings({
  standings,
  paging,
  loading,
  updated,
  autoRefresh,
  setAutoRefresh,
  refresh,
  refreshing,
  onReveal,
  confirmDialog,
  contestId,
}: {
  contestId?: number;
  standings: StandingsResponse;
  paging: ScoreboardPaging;
  loading: boolean;
  updated: string;
  autoRefresh: boolean;
  setAutoRefresh: (on: boolean) => void;
  refresh: () => void;
  refreshing: boolean;
  onReveal: () => void;
  confirmDialog: ReactNode;
}) {
  const { t, locale } = useTranslation();
  const {
    phase,
    frozen,
    can_reveal,
    contestants_frozen_since_ms,
    problem_labels,
    problems,
    problem_stats,
    tries_shown,
    full_board,
    rows,
  } = standings;
  const [team, setTeam] = useState<StandingsEntry | null>(null);
  const [openCell, setOpenCell] = useState<OpenCell | null>(null);
  const onOpenCell =
    tries_shown && contestId !== undefined ? setOpenCell : undefined;
  const body = useRef<HTMLTableSectionElement>(null);
  useRankMotion(body, rows, {
    view: JSON.stringify([contestId, paging.params]),
    firstPage: standings.pagination.page === 1,
    loading,
  });

  const since =
    standings.frozen_since_ms != null
      ? formatDateTime(standings.frozen_since_ms, locale)
      : '';
  // Only someone on the board has results of their own to look up.
  const onBoard = standings.pinned !== null;
  const frozenHint =
    phase === 'after'
      ? onBoard
        ? t('icpc.scoreboard.frozenHint.afterOwn', { since })
        : t('icpc.scoreboard.frozenHint.after', { since })
      : onBoard
        ? t('icpc.scoreboard.frozenHint.duringOwn', { since })
        : t('icpc.scoreboard.frozenHint.during', { since });

  // The board never widens its container: a narrow screen scrolls the
  // table inside its border instead of clipping its last columns.
  return (
    <div className="min-w-0 max-w-full">
      {confirmDialog}
      <TeamDialog entry={team} onClose={() => setTeam(null)} />
      {contestId !== undefined && (
        <AttemptsDialog
          contestId={contestId}
          cell={openCell}
          onClose={() => setOpenCell(null)}
        />
      )}
      <div className="flex items-center justify-between mb-3 flex-wrap gap-2">
        <PhaseBar phase={phase} frozen={frozen} />
        <div className="flex items-center gap-3">
          {can_reveal && contestId !== undefined && (
            // The ceremony reveals the board team by team; revealing it
            // here shows the final board at once.
            <Button asChild size="sm">
              <Link to={presentationPath(contestId)}>
                {t('icpc.results.action')}
              </Link>
            </Button>
          )}
          {can_reveal && (
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={onReveal}
            >
              {t('icpc.scoreboard.reveal')}
            </Button>
          )}
          <span className="text-xs text-muted-foreground">{updated}</span>
          <WithTooltip content={t('icpc.scoreboard.refresh')}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="-mx-2 h-8 w-8"
              onClick={refresh}
              disabled={refreshing}
              aria-label={t('icpc.scoreboard.refresh')}
            >
              <RefreshIcon />
            </Button>
          </WithTooltip>
          {/* For as long as the board may change, so that whoever turned it
              off can turn it on again for the reveal. */}
          {standings.live && (
            <Label className="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer font-normal">
              <Switch
                checked={autoRefresh}
                onCheckedChange={setAutoRefresh}
                aria-label={t('icpc.scoreboard.autoRefresh')}
              />
              {t('icpc.scoreboard.autoRefresh')}
            </Label>
          )}
        </div>
      </div>

      {frozen && (
        <p className="mb-3 text-sm text-muted-foreground">{frozenHint}</p>
      )}

      {!full_board && rows.length > 0 && (
        <p className="mb-3 text-sm text-muted-foreground">
          {phase === 'during'
            ? t('icpc.scoreboard.ownRowUntilEnd')
            : t('icpc.scoreboard.ownRow')}
        </p>
      )}

      {contestants_frozen_since_ms != null && (
        <div
          role="status"
          className="flex items-start gap-2 mb-3 py-2 px-4 rounded-md border border-amber-500/40 bg-amber-500/10 text-sm text-foreground"
        >
          <LockIcon className="mt-1 shrink-0" />
          <span>
            {t('icpc.scoreboard.liveOverFreeze', {
              since: formatDateTime(contestants_frozen_since_ms, locale),
            })}
          </span>
        </div>
      )}

      <ScoreboardPager
        paging={paging}
        rows={rows}
        body={standings}
        loading={loading}
        userId={(entry) => entry.user_id}
        empty={
          <div className="py-12 text-center text-muted-foreground">
            {!full_board
              ? t('icpc.scoreboard.hidden')
              : phase === 'before'
                ? t('icpc.scoreboard.empty.before')
                : phase === 'during'
                  ? t('icpc.scoreboard.empty.during')
                  : t('icpc.scoreboard.empty.after')}
          </div>
        }
      >
        {(page) => (
          <div className="space-y-2">
            <div
              // Scrolls inside a window's height, so the problem letters stay
              // over the cells of a long board, and sideways on a narrow
              // screen: reachable by keyboard.
              className="max-h-[85dvh] scroll-pt-20 overflow-auto rounded-lg border border-border print:max-h-none"
              tabIndex={0}
              role="region"
              aria-label={t('icpc.scoreboard.table')}
            >
              {/* Its lines are the cells' own, so a moving row takes its line
                along. Clipped below, where a team climbing onto the page
                comes from, so its way there adds nothing to scroll. */}
              <div className="w-fit min-w-full overflow-y-clip">
                <table className="relative w-full border-separate border-spacing-0 min-w-[500px]">
                  <thead className="sticky top-0 z-[4]">
                    <tr>
                      <th className={cn(HEAD, RANK_COLUMN, 'text-center')}>
                        {t('icpc.scoreboard.header.rank')}
                      </th>
                      <th
                        className={cn(
                          HEAD,
                          TEAM_COLUMN,
                          'w-full min-w-36 px-3 text-left',
                        )}
                      >
                        {t('icpc.scoreboard.header.team')}
                      </th>
                      <th
                        className={cn(HEAD, 'px-3 text-center')}
                        style={{ width: 76 }}
                      >
                        {t('icpc.scoreboard.header.solved')}
                      </th>
                      <th
                        className={cn(HEAD, 'px-3 text-center')}
                        style={{ width: 70 }}
                      >
                        {t('icpc.scoreboard.header.penalty')}
                      </th>
                      {problem_labels.map((label, i) => (
                        <th
                          key={label}
                          className={cn(HEAD, 'min-w-11 px-1 text-center')}
                        >
                          <ProblemLetter
                            label={label}
                            problem={problems?.[i]}
                            contestId={contestId}
                          />
                        </th>
                      ))}
                    </tr>
                    {problem_stats && (
                      <ProblemStatsRow
                        labels={problem_labels}
                        stats={problem_stats}
                      />
                    )}
                  </thead>
                  <tbody ref={body}>
                    {page.pinned && (
                      <RankRow
                        key={`pinned-${page.pinned.user_id}`}
                        entry={page.pinned}
                        problemLabels={problem_labels}
                        viewer={page.viewerDescriptionId}
                        pinned
                        onOpenTeam={setTeam}
                        onOpenCell={onOpenCell}
                      />
                    )}
                    {page.rows.map((entry) => (
                      <RankRow
                        key={entry.user_id}
                        entry={entry}
                        problemLabels={problem_labels}
                        viewer={
                          page.isViewer(entry)
                            ? page.viewerDescriptionId
                            : undefined
                        }
                        onOpenTeam={setTeam}
                        onOpenCell={onOpenCell}
                      />
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
            {[...page.rows, ...(page.pinned ? [page.pinned] : [])].some(
              (entry) =>
                Object.values(entry.problems).some((cell) => cell.first_solve),
            ) && (
              <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
                <span
                  aria-hidden
                  className={cn('h-3 w-3 rounded-sm', FIRST_SOLVE)}
                />
                {t('icpc.scoreboard.firstSolve')}
              </p>
            )}
          </div>
        )}
      </ScoreboardPager>
    </div>
  );
}

const HEAD =
  'py-2 text-sm font-medium text-foreground/80 border-b border-border bg-muted whitespace-nowrap';

// The rank and the team stay in view, side by side, over the problems a
// narrow screen scrolls.
const RANK_COLUMN = 'sticky left-0 z-[1] w-12 min-w-12 px-1';
const TEAM_COLUMN = 'sticky left-12 z-[1]';

/** A problem's letter, a link to the problem for a viewer who may open it. */
function ProblemLetter({
  label,
  problem,
  contestId,
}: {
  label: string;
  problem: NamedProblem | undefined;
  contestId?: number;
}) {
  if (!problem || contestId === undefined) return <>{label}</>;
  return (
    <Link
      to={`/contests/${contestId}/problems/${problem.id}`}
      title={problem.title}
      className="-mx-1 -my-2 block px-1 py-2 hover:underline focus-visible:outline-2 focus-visible:outline-ring"
    >
      {label}
    </Link>
  );
}

// Opaque: the rows scroll under it.
const STATS_CELL =
  'py-1 border-b border-border whitespace-nowrap bg-[color-mix(in_oklab,hsl(var(--muted))_60%,hsl(var(--background)))]';

/**
 * The row under the problem letters: for each problem, the teams that solved
 * it over the teams that tried it ("12/40"), counted by the server over the
 * whole board this viewer sees.
 */
function ProblemStatsRow({
  labels,
  stats,
}: {
  labels: string[];
  stats: Record<string, ProblemStat>;
}) {
  const { t } = useTranslation();
  return (
    <tr>
      <th
        scope="row"
        colSpan={2}
        className={cn(
          STATS_CELL,
          'sticky left-0 z-[1] px-3 text-right text-xs font-normal text-muted-foreground',
        )}
      >
        {t('icpc.scoreboard.problemStats')}
      </th>
      <td colSpan={2} aria-hidden className={STATS_CELL} />
      {labels.map((label) => {
        const stat = stats[label] ?? { solved: 0, attempted: 0 };
        return (
          <td
            key={label}
            className={cn(
              STATS_CELL,
              'px-1 text-center font-mono tabular-nums text-xs leading-tight',
            )}
            title={t('icpc.scoreboard.problemStatsCell', {
              label,
              solved: stat.solved,
              attempted: stat.attempted,
            })}
          >
            {/* Two lines, as the cells below: thirteen problems then fit a
                laptop's width. */}
            <div className="font-semibold text-emerald-700 dark:text-emerald-400">
              {stat.solved}
            </div>
            <div className="text-muted-foreground">/{stat.attempted}</div>
          </td>
        );
      })}
    </tr>
  );
}

function RankRow({
  entry,
  problemLabels,
  viewer,
  pinned = false,
  onOpenTeam,
  onOpenCell,
}: {
  entry: StandingsEntry;
  problemLabels: string[];
  /** The id of the "Your row" text, on the viewer's own row. */
  viewer?: string;
  /** Drawn above a page it is not on. */
  pinned?: boolean;
  onOpenTeam: (entry: StandingsEntry) => void;
  /** Opens a cell's tries; absent when the viewer may not open them. */
  onOpenCell?: (cell: OpenCell) => void;
}) {
  const { t } = useTranslation();
  const name = getUserDisplayName(entry);
  const disqualified = entry.disqualified === true;
  return (
    <tr
      aria-describedby={viewer}
      data-team={pinned ? undefined : entry.user_id}
      className={cn(
        // Its tint is opaque: rows pass over each other as places change,
        // and the team stays in view over the problems a narrow screen
        // scrolls.
        'relative bg-(--icpc-row) transition-colors duration-150',
        disqualified
          ? '[--icpc-row:color-mix(in_oklab,hsl(var(--muted))_40%,hsl(var(--background)))]'
          : viewer
            ? '[--icpc-row:color-mix(in_oklab,hsl(var(--primary))_5%,hsl(var(--background)))]'
            : '[--icpc-row:hsl(var(--background))]',
        'hover:[--icpc-row:color-mix(in_oklab,hsl(var(--muted))_50%,hsl(var(--background)))]',
        pinned && 'icpc-pinned',
        // Shown but set apart: its results count for nothing.
        disqualified && 'text-muted-foreground',
      )}
    >
      <td
        className={cn(
          RANK_COLUMN,
          'py-1.5 border-b border-border bg-(--icpc-row) text-center transition-colors duration-150',
        )}
      >
        {disqualified ? (
          <DisqualifiedRank reason={entry.disqualified_reason} />
        ) : (
          <RankBadge rank={entry.rank} solved={entry.solved} />
        )}
      </td>
      <td
        className={cn(
          TEAM_COLUMN,
          'max-w-0 py-1.5 px-3 border-b border-border bg-(--icpc-row) text-sm font-medium transition-colors duration-150',
          disqualified && 'line-through decoration-muted-foreground/60',
        )}
        title={
          entry.organization
            ? `${name} (${entry.username}) · ${entry.organization}`
            : `${name} (${entry.username})`
        }
      >
        {/* One line per team: its school gives way first, then a long name
            is cut, and the cell's tooltip holds both whole with the
            username. A click shows the team. */}
        <div className="flex items-baseline gap-2">
          <button
            type="button"
            onClick={() => onOpenTeam(entry)}
            aria-haspopup="dialog"
            className="min-w-0 truncate text-left hover:underline focus-visible:outline-2 focus-visible:outline-ring"
          >
            {name}
          </button>
          {entry.organization && (
            <span className="hidden min-w-0 shrink-[9999] truncate text-xs font-normal text-muted-foreground sm:inline">
              {entry.organization}
            </span>
          )}
        </div>
      </td>
      <td
        className="py-1.5 px-3 border-b border-border text-center font-bold font-mono tabular-nums text-sm"
        style={{ width: 60 }}
      >
        {entry.solved}
      </td>
      <td
        className="py-1.5 px-3 border-b border-border text-center font-mono tabular-nums text-sm text-muted-foreground"
        style={{ width: 70 }}
      >
        {entry.penalty}
      </td>
      {problemLabels.map((label) => (
        <ProblemCellView
          key={label}
          cell={entry.problems[label]}
          onOpen={onOpenCell && (() => onOpenCell({ entry, label }))}
          openLabel={t('icpc.attempts.open', { team: name, label })}
        />
      ))}
    </tr>
  );
}

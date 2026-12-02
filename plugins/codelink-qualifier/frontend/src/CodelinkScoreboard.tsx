import { usePluginApi } from '@broccoli/web-sdk/api';
import {
  allScoreboardRows,
  ScoreboardPager,
  useScoreboardExport,
  useScoreboardPaging,
} from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Badge,
  Button,
  Label,
  RefreshFailedNotice,
  Switch,
} from '@broccoli/web-sdk/ui';
import { cn, getUserDisplayName } from '@broccoli/web-sdk/utils';
import { type ReactNode, useMemo, useState } from 'react';
import { Link } from 'react-router';

import { type ExportText, standingsTable } from './export-table';
import type { ProblemCell, Standing, StandingsResponse } from './types';
import { codelinkPath, useCodelinkQuery } from './useCodelinkQuery';

/** How the board may be ranked: the server ranks it (`?ranking=`). */
type RankingMode = 'points' | 'accepted';

/** Ranking modes offered by the toggle, in display order. */
const RANKING_MODES: readonly RankingMode[] = ['points', 'accepted'];

interface Props {
  contestId?: number;
  children?: ReactNode;
}

function formatTime(seconds: number) {
  const minutes = Math.floor(seconds / 60);
  return `${minutes}:${String(seconds % 60).padStart(2, '0')}`;
}

function Cell({
  cell,
  acceptedView,
}: {
  cell?: ProblemCell;
  acceptedView: boolean;
}) {
  const { t } = useTranslation();
  return (
    <td
      className={cn(
        'border-b border-border px-3 py-2 text-center',
        cell &&
          (acceptedView || cell.status === 'credited') &&
          'bg-emerald-500/10',
        !acceptedView && cell?.status === 'slots_full' && 'bg-amber-500/10',
        !acceptedView &&
          cell?.status === 'after_qualification' &&
          'bg-muted/50',
      )}
    >
      {cell ? (
        <div
          title={t(
            acceptedView
              ? 'codelink-qualifier.cell.accepted'
              : `codelink-qualifier.cell.${cell.status}`,
          )}
        >
          <div className="whitespace-nowrap text-xs font-medium">
            {acceptedView
              ? t('codelink-qualifier.cell.acceptedShort')
              : cell.status === 'credited'
                ? t('codelink-qualifier.cell.slot', { slot: cell.slot })
                : t(`codelink-qualifier.cell.${cell.status}`)}
          </div>
          <div className="mt-1 font-mono text-xs text-muted-foreground">
            {formatTime(cell.time_seconds)}
          </div>
        </div>
      ) : (
        <span
          aria-label={t('codelink-qualifier.cell.noAc')}
          className="text-muted-foreground"
        >
          —
        </span>
      )}
    </td>
  );
}

/**
 * A row's qualification: its verdict until the advancement is decided, then
 * whether it advanced directly, as a reserve, or not at all.
 */
function qualificationStatus(data: StandingsResponse) {
  const reserveIds = new Set(data.advancement?.reserve_user_ids ?? []);
  const directIds = new Set(data.advancement?.direct_user_ids ?? []);
  return (row: Standing) => {
    if (!data.advancement) return row.qualification_verdict;
    if (directIds.has(row.user_id)) return 'qualified';
    return reserveIds.has(row.user_id) ? 'reserve' : 'not_advanced';
  };
}

/** The export table's words, in the viewer's language. */
function exportText(
  data: StandingsResponse,
  t: ReturnType<typeof useTranslation>['t'],
): ExportText {
  const statusFor = qualificationStatus(data);
  return {
    username: t('codelink-qualifier.export.username'),
    displayName: t('codelink-qualifier.export.displayName'),
    points: t('codelink-qualifier.table.score'),
    credited: t('codelink-qualifier.table.credited'),
    solved: t('codelink-qualifier.table.accepted'),
    qualification: t('codelink-qualifier.table.status'),
    qualificationTime: t('codelink-qualifier.export.qualificationTime'),
    problemStatus: (label) =>
      t('codelink-qualifier.export.problemStatus', { label }),
    problemTime: (label) =>
      t('codelink-qualifier.export.problemTime', { label }),
    qualificationOf: (row) => {
      const status = statusFor(row);
      return status ? t(`codelink-qualifier.status.${status}`) : null;
    },
    creditStatus: (status) => t(`codelink-qualifier.cell.${status}`),
  };
}

export function CodelinkScoreboard({ contestId, children }: Props) {
  const { t } = useTranslation();
  const [autoRefresh, setAutoRefresh] = useState(true);
  const [rankingMode, setRankingMode] = useState<RankingMode>('points');
  const paging = useScoreboardPaging();
  const params = new URLSearchParams(paging.params);
  params.set('ranking', rankingMode);
  const { data, isError, isPending, isFetching, isPlaceholderData, refetch } =
    useCodelinkQuery<StandingsResponse>(
      contestId,
      'standings',
      autoRefresh,
      params.toString(),
    );
  const api = usePluginApi('codelink-qualifier');
  // The page exports the whole board in its official order, fetched when
  // asked, with the values as they are, not as the cells draw them.
  const hasRows = (data?.pagination.total ?? 0) > 0 || paging.query !== '';
  const exporter = useMemo(
    () =>
      contestId !== undefined && hasRows
        ? {
            table: async () => {
              const { body, rows } = await allScoreboardRows(
                (page) =>
                  api.get<StandingsResponse>(
                    codelinkPath(contestId, 'standings', page),
                  ),
                (page) => page.rows,
              );
              const board = { ...body, rows };
              return standingsTable(board, exportText(board, t));
            },
          }
        : null,
    [api, contestId, hasRows, t],
  );
  useScoreboardExport(exporter);

  if (!contestId) return <>{children}</>;
  if (isPending)
    return (
      <p className="p-6 text-muted-foreground">
        {t('codelink-qualifier.loading')}
      </p>
    );
  if (!data) {
    return (
      <div role="alert" className="rounded-lg border border-border p-4">
        <p>{t('codelink-qualifier.loadError')}</p>
        <Button
          variant="outline"
          className="mt-2"
          onClick={() => void refetch()}
        >
          {t('codelink-qualifier.refresh')}
        </Button>
      </div>
    );
  }

  const reserveIds = new Set(data.advancement?.reserve_user_ids ?? []);
  const directIds = new Set(data.advancement?.direct_user_ids ?? []);
  const acceptedView = rankingMode === 'accepted';
  const statusFor = qualificationStatus(data);

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <Badge variant="outline">
            {t(`codelink-qualifier.phase.${data.phase}`)}
          </Badge>
          <span className="text-sm font-semibold">
            {t('codelink-qualifier.qualifiedCount', {
              count: data.qualified_count,
            })}
          </span>
          {data.advancement && (
            <>
              <Badge variant="outline">
                {t('codelink-qualifier.reserveCount', {
                  count: reserveIds.size,
                })}
              </Badge>
              <span className="text-sm font-semibold">
                {t('codelink-qualifier.advancementCount', {
                  count: directIds.size + reserveIds.size,
                  total: data.advancement_slots,
                })}
              </span>
            </>
          )}
        </div>
        <div className="flex items-center gap-3">
          {data.scoreboard_refresh_seconds > 0 ? (
            <Label className="flex items-center gap-2 text-sm">
              <Switch
                checked={autoRefresh}
                onCheckedChange={setAutoRefresh}
                aria-labelledby="codelink-qualifier-auto-refresh"
              />
              <span id="codelink-qualifier-auto-refresh">
                {t('codelink-qualifier.autoRefresh', {
                  seconds: data.scoreboard_refresh_seconds,
                })}
              </span>
            </Label>
          ) : (
            <span className="text-sm text-muted-foreground">
              {t('codelink-qualifier.manualRefreshOnly')}
            </span>
          )}
          <Button
            variant="outline"
            size="sm"
            disabled={isFetching}
            onClick={() => void refetch()}
          >
            {t('codelink-qualifier.refresh')}
          </Button>
        </div>
      </div>

      <div
        role="group"
        aria-label={t('codelink-qualifier.ranking.label')}
        className="flex flex-wrap gap-2"
      >
        {RANKING_MODES.map((mode) => (
          <Button
            key={mode}
            variant={rankingMode === mode ? 'default' : 'outline'}
            size="sm"
            aria-pressed={rankingMode === mode}
            onClick={() => {
              setRankingMode(mode);
              paging.setPage(1);
            }}
          >
            {t(`codelink-qualifier.ranking.${mode}`)}
          </Button>
        ))}
      </div>

      {isError && <RefreshFailedNotice retry={() => void refetch()} />}
      {data.expected_problem_count > 0 &&
        data.problem_count !== data.expected_problem_count && (
          <p role="status" className="rounded-md bg-amber-500/10 p-3 text-sm">
            {t('codelink-qualifier.problemCount', {
              actual: data.problem_count,
              expected: data.expected_problem_count,
            })}
          </p>
        )}
      {data.pending_submissions > 0 && (
        <p role="status" className="rounded-md bg-amber-500/10 p-3 text-sm">
          {t('codelink-qualifier.pending', { count: data.pending_submissions })}
        </p>
      )}
      {data.advancement && data.advancement.over_capacity > 0 && (
        <p role="status" className="rounded-md bg-amber-500/10 p-3 text-sm">
          {t('codelink-qualifier.overCapacity', {
            count: data.advancement.over_capacity,
          })}
        </p>
      )}
      {data.advancement && data.advancement.unfilled_slots > 0 && (
        <p role="status" className="rounded-md bg-amber-500/10 p-3 text-sm">
          {t('codelink-qualifier.unfilledSlots', {
            count: data.advancement.unfilled_slots,
          })}
        </p>
      )}

      <section
        hidden={acceptedView}
        aria-label={t('codelink-qualifier.slots.title')}
      >
        <h2 className="mb-2 text-sm font-semibold">
          {t('codelink-qualifier.slots.title')}
        </h2>
        <div className="grid grid-cols-2 gap-2 md:grid-cols-4 xl:grid-cols-8">
          {data.problems.map((problem) => (
            <div
              key={problem.problem_id}
              className="min-w-0 rounded-lg border border-border bg-card p-3"
            >
              <div className="mb-2 flex flex-wrap items-center justify-between gap-1">
                <Link
                  className="font-semibold hover:underline"
                  to={`/contests/${contestId}/problems/${problem.problem_id}`}
                >
                  {problem.label}
                </Link>
                <Badge variant="outline" className="text-xs">
                  {t('codelink-qualifier.points', { points: problem.points })}
                </Badge>
                <span className="text-xs text-muted-foreground">
                  {t('codelink-qualifier.slots.remaining', {
                    count: problem.remaining,
                  })}
                </span>
              </div>
              {Array.from({ length: data.slots_per_problem }, (_, slot) => {
                const award = problem.awards[slot];
                return (
                  <div
                    key={slot}
                    className="truncate text-xs leading-6"
                    title={
                      award
                        ? `${getUserDisplayName(award)} (${award.username})`
                        : undefined
                    }
                  >
                    <span className="mr-1 text-muted-foreground">
                      {slot + 1}.
                    </span>
                    {award
                      ? getUserDisplayName(award)
                      : t('codelink-qualifier.slots.available')}
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      </section>

      <p className="text-sm text-muted-foreground">
        {t(
          acceptedView
            ? 'codelink-qualifier.ranking.acceptedLegend'
            : 'codelink-qualifier.legend',
          {
            slots_per_problem: data.slots_per_problem,
          },
        )}
      </p>
      <ScoreboardPager
        paging={paging}
        rows={data.rows}
        body={data}
        loading={isPlaceholderData}
        userId={(row) => row.user_id}
        empty={
          <p className="rounded-lg border border-dashed p-8 text-center text-sm text-muted-foreground">
            {t('codelink-qualifier.empty')}
          </p>
        }
      >
          {(page) => (
            <div className="overflow-x-auto rounded-lg border border-border">
              <table className="w-full text-sm">
                <caption className="sr-only">
                  {t(
                    acceptedView
                      ? 'codelink-qualifier.ranking.acceptedCaption'
                      : 'codelink-qualifier.table.caption',
                  )}
                </caption>
                <thead className="bg-muted/50">
                  <tr>
                    {acceptedView && (
                      <th scope="col" className="px-3 py-3 text-center">
                        {t('codelink-qualifier.table.rank')}
                      </th>
                    )}
                    <th scope="col" className="px-3 py-3 text-left">
                      {t('codelink-qualifier.table.contestant')}
                    </th>
                    {!acceptedView && (
                      <th scope="col" className="px-3 py-3 text-center">
                        {t('codelink-qualifier.table.status')}
                      </th>
                    )}
                    <th scope="col" className="px-3 py-3 text-center">
                      {t(
                        acceptedView
                          ? 'codelink-qualifier.table.accepted'
                          : 'codelink-qualifier.table.score',
                      )}
                    </th>
                    {!acceptedView && (
                      <th scope="col" className="px-3 py-3 text-center">
                        {t('codelink-qualifier.table.time')}
                      </th>
                    )}
                    {data.problems.map((p) => (
                      <th
                        key={p.problem_id}
                        scope="col"
                        className="px-3 py-3 text-center"
                      >
                        <div>{p.label}</div>
                        {!acceptedView && (
                          <div className="mt-1 text-xs font-normal text-muted-foreground">
                            {t('codelink-qualifier.points', {
                              points: p.points,
                            })}
                          </div>
                        )}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {[
                    ...(page.pinned ? [{ row: page.pinned, pinned: true }] : []),
                    ...page.rows.map((row) => ({ row, pinned: false })),
                  ].map(({ row, pinned }) => (
                    <tr
                      key={pinned ? `pinned-${row.user_id}` : row.user_id}
                      aria-describedby={
                        page.isViewer(row)
                          ? page.viewerDescriptionId
                          : undefined
                      }
                      className={`${
                        page.isViewer(row) ? 'bg-primary/5' : ''
                      } ${pinned ? 'border-b-2 border-primary/30' : ''}`}
                    >
                      {acceptedView && (
                        <td className="border-b border-border px-3 py-3 text-center font-mono">
                          {row.rank}
                        </td>
                      )}
                      <th
                        scope="row"
                        title={row.username}
                        className="whitespace-nowrap border-b border-border px-3 py-3 text-left font-medium"
                      >
                        {getUserDisplayName(row)}
                      </th>
                      {!acceptedView && (
                        <td className="whitespace-nowrap border-b border-border px-3 py-3 text-center">
                          {statusFor(row) ? (
                            <Badge
                              variant={
                                statusFor(row) === 'qualified'
                                  ? 'default'
                                  : 'outline'
                              }
                            >
                              {t(`codelink-qualifier.status.${statusFor(row)}`)}
                            </Badge>
                          ) : (
                            <span
                              aria-label={t(
                                'codelink-qualifier.status.noVerdict',
                              )}
                              className="text-muted-foreground"
                            >
                              —
                            </span>
                          )}
                        </td>
                      )}
                      <td className="border-b border-border px-3 py-3 text-center font-mono">
                        <div className="font-semibold">
                          {acceptedView
                            ? row.accepted
                            : t('codelink-qualifier.points', {
                                points: row.score,
                              })}
                        </div>
                        {!acceptedView && (
                          <div className="mt-1 whitespace-nowrap text-xs text-muted-foreground">
                            {t('codelink-qualifier.creditedProblems', {
                              count: row.credited,
                            })}
                          </div>
                        )}
                      </td>
                      {!acceptedView && (
                        <td className="border-b border-border px-3 py-3 text-center font-mono">
                          {row.qualified_at_seconds === null
                            ? '—'
                            : formatTime(row.qualified_at_seconds)}
                        </td>
                      )}
                      {data.problems.map((p) => (
                        <Cell
                          key={p.problem_id}
                          cell={row.problems[String(p.problem_id)]}
                          acceptedView={acceptedView}
                        />
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
      </ScoreboardPager>
    </div>
  );
}

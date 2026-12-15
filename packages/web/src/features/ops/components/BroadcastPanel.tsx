import {
  type ApiSchemas,
  serverNow,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import {
  Button,
  EmptyState,
  PaginatedList,
  QueryView,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQueryClient } from '@tanstack/react-query';
import { AlertTriangle, Radio, X } from 'lucide-react';
import { Fragment, useState } from 'react';
import { toast } from 'sonner';

import { systemOverviewKey } from '@/features/system/hooks/useSystemOverview';
import type { MessageKey } from '@/lib/i18n/catalog';

import {
  LIVE_LIST,
  PAGE_SIZE,
  useFilteredPage,
  usePageInRange,
} from '../paging';
import { useDuration } from '../use-duration';
import { Chip } from './OpsFilters';

type WatchedSource = ApiSchemas['WatchedSource'];
type Health = ApiSchemas['BroadcastSourceHealth'];
type Issue = ApiSchemas['BroadcastIssueResponse'];

/** The words for the conditions the broadcast pages report; another
    page's own word shows as it is. A report's summary is the technical
    detail beside it, as the page wrote it. */
const CONDITION_LABEL: Record<string, MessageKey> = {
  crash: 'ops.broadcast.issue.crash',
  feed: 'ops.broadcast.issue.feed',
  obs: 'ops.broadcast.issue.obs',
  stream: 'ops.broadcast.issue.stream',
  frames: 'ops.broadcast.issue.frames',
  reloaded: 'ops.broadcast.issue.reloaded',
  media: 'ops.broadcast.issue.media',
  'media-restart': 'ops.broadcast.issue.media-restart',
  relay: 'ops.broadcast.issue.relay',
};

const HEALTH_DOT: Record<Health, string> = {
  silent: 'bg-destructive',
  degraded: 'bg-amber-500',
  behind: 'bg-amber-500',
  live: 'bg-emerald-600',
};
const HEALTH_LABEL = {
  silent: 'ops.broadcast.health.silent',
  degraded: 'ops.broadcast.health.degraded',
  behind: 'ops.broadcast.health.behind',
  live: 'ops.broadcast.health.live',
} as const;

const watchedKey = ['ops', 'broadcast-sources'] as const;

/**
 * Every running contest's broadcast sources (overlays, check pages, the
 * console), the ones in trouble first, so an operator sees which OBS went
 * quiet before the director does. A source shows its key's label, never
 * the key.
 */
export function BroadcastPanel() {
  const { t } = useTranslation();
  const [contest, setContest] = useState<number | null>(null);
  const [page, setPage] = useFilteredPage(String(contest));
  const query = useWatchedSources(contest, page);
  const loaded = loadedData(useQueryState(query));
  usePageInRange(page, loaded?.pagination.total_pages, setPage);
  const contests = loaded?.contests ?? [];

  return (
    <div className="space-y-3">
      {contests.length > 1 && (
        <div className="flex flex-wrap gap-2">
          <Chip
            pressed={contest === null}
            onClick={() => setContest(null)}
            label={t('ops.broadcast.allContests')}
          />
          {contests.map((c) => (
            <Chip
              key={c.id}
              pressed={contest === c.id}
              onClick={() => setContest(contest === c.id ? null : c.id)}
              label={c.title}
              figure={
                c.silent + c.degraded + c.behind > 0
                  ? t('ops.broadcast.inTrouble', {
                      count: c.silent + c.degraded + c.behind,
                    })
                  : String(c.live)
              }
            />
          ))}
        </div>
      )}
      <QueryView
        query={query}
        isEmpty={(data) => data.pagination.total === 0}
        empty={
          <EmptyState
            icon={
              <Radio className="h-6 w-6 text-muted-foreground" aria-hidden />
            }
          >
            {t('ops.broadcast.empty')}
          </EmptyState>
        }
      >
        {(data) => (
          <PaginatedList
            items={data.sources}
            pagination={data.pagination}
            onPageChange={setPage}
            loading={query.isFetching}
          >
            {(sources) => (
              <div className="overflow-x-auto rounded-lg border bg-card">
                <table className="w-full text-sm">
                  <thead className="text-xs text-muted-foreground">
                    <tr className="border-b text-left">
                      <th className="px-3 py-2 font-normal">
                        {t('ops.broadcast.col.source')}
                      </th>
                      <th className="px-3 py-2 font-normal">
                        {t('ops.broadcast.col.contest')}
                      </th>
                      <th className="px-3 py-2 font-normal">
                        {t('ops.broadcast.col.key')}
                      </th>
                      <th className="px-3 py-2 font-normal">
                        {t('ops.broadcast.col.showing')}
                      </th>
                      <th className="px-3 py-2 text-right font-normal">
                        {t('ops.broadcast.col.dataAge')}
                      </th>
                      <th className="px-3 py-2 text-right font-normal">
                        {t('ops.broadcast.col.lastSeen')}
                      </th>
                      <th className="px-3 py-2 font-normal">
                        {t('ops.broadcast.col.release')}
                      </th>
                      <th className="w-10" />
                    </tr>
                  </thead>
                  <tbody className="divide-y">
                    {sources.map((row) => (
                      <Fragment key={`${row.contest_id}:${row.source}`}>
                        <SourceRow
                          row={row}
                          contestTitle={
                            data.contests.find((c) => c.id === row.contest_id)
                              ?.title ?? ''
                          }
                        />
                        {row.issues.length > 0 && (
                          <IssuesRow issues={row.issues} />
                        )}
                      </Fragment>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </PaginatedList>
        )}
      </QueryView>
    </div>
  );
}

function useWatchedSources(contest: number | null, page: number) {
  const apiClient = useApiClient();
  return useLiveQuery({
    queryKey: [...watchedKey, { contest, page }],
    pace: 5_000,
    live: {
      pollOnly:
        "a source's state follows its feed's heartbeats, which no event names",
    },
    ...LIVE_LIST,
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/admin/system/broadcast-sources',
        {
          params: {
            query: {
              contest_id: contest ?? undefined,
              page,
              per_page: PAGE_SIZE,
            },
          },
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

function SourceRow({
  row,
  contestTitle,
}: {
  row: WatchedSource;
  contestTitle: string;
}) {
  const { t } = useTranslation();
  const duration = useDuration();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const errorMessage = useErrorMessage();
  const [forgetting, setForgetting] = useState(false);
  const silentFor = Math.max(
    0,
    Math.round((serverNow() - new Date(row.last_seen_at).getTime()) / 1000),
  );

  async function forget() {
    setForgetting(true);
    try {
      const { error } = await apiClient.DELETE(
        '/contests/{id}/broadcast/sources/{source}',
        { params: { path: { id: row.contest_id, source: row.source } } },
      );
      if (error) {
        toast.error(errorMessage(error, t('ops.broadcast.forgetFailed')));
        return;
      }
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: watchedKey }),
        queryClient.invalidateQueries({ queryKey: systemOverviewKey }),
      ]);
    } finally {
      setForgetting(false);
    }
  }

  return (
    <tr data-health={row.health}>
      <td className="max-w-64 px-3 py-2">
        <div className="flex min-w-0 items-center gap-2">
          <span
            className={cn(
              'size-2 shrink-0 rounded-full',
              HEALTH_DOT[row.health],
            )}
            aria-hidden
          />
          <span className="truncate font-medium">{row.source}</span>
          <span
            className={cn(
              'shrink-0 text-xs',
              row.health === 'live'
                ? 'text-muted-foreground'
                : row.health === 'silent'
                  ? 'text-destructive'
                  : 'text-amber-600 dark:text-amber-400',
            )}
          >
            {t(HEALTH_LABEL[row.health])}
          </span>
        </div>
        <div className="truncate text-xs text-muted-foreground">
          {row.kind}
          {row.address ? ` · ${row.address}` : ''}
        </div>
      </td>
      <td className="max-w-48 truncate px-3 py-2">{contestTitle}</td>
      <td className="max-w-40 px-3 py-2">
        <div className="truncate">{row.key_label}</div>
        <div className="text-xs text-muted-foreground">
          {t('ops.broadcast.keyHint', { hint: row.key_hint })}
        </div>
      </td>
      <td className="px-3 py-2">{row.showing}</td>
      <td className="px-3 py-2 text-right tabular-nums">
        {row.data_age_ms != null
          ? duration(Math.round(row.data_age_ms / 1000))
          : ''}
      </td>
      <td className="px-3 py-2 text-right tabular-nums">
        {t('ops.broadcast.ago', { duration: duration(silentFor) })}
      </td>
      <td className="max-w-32 truncate px-3 py-2 text-xs text-muted-foreground">
        {row.release}
      </td>
      <td className="px-1 py-2">
        <Button
          variant="ghost"
          size="icon"
          className="h-8 w-8"
          aria-label={t('ops.broadcast.forget', { source: row.source })}
          disabled={forgetting}
          onClick={forget}
        >
          <X className="h-4 w-4" />
        </Button>
      </td>
    </tr>
  );
}

/** What a source reported going wrong on its own page, the latest first:
    under its row, so a silent overlay shows why. */
function IssuesRow({ issues }: { issues: readonly Issue[] }) {
  const { t } = useTranslation();
  const duration = useDuration();
  return (
    <tr className="border-t-0 bg-muted/30">
      <td colSpan={8} className="px-3 pb-2 pt-0">
        <ul className="space-y-1">
          {issues.map((issue) => {
            const label = CONDITION_LABEL[issue.condition];
            const ago = Math.max(
              0,
              Math.round(
                (serverNow() - new Date(issue.last_at).getTime()) / 1000,
              ),
            );
            return (
              <li key={issue.condition} className="text-sm">
                <div className="flex min-w-0 items-baseline gap-2">
                  <AlertTriangle
                    className="h-3.5 w-3.5 shrink-0 self-center text-amber-600 dark:text-amber-400"
                    aria-hidden
                  />
                  <span className="shrink-0 font-medium">
                    {label ? t(label) : issue.condition}
                  </span>
                  <span className="min-w-0 truncate" title={issue.summary}>
                    {issue.summary}
                  </span>
                  <span className="ml-auto shrink-0 text-xs tabular-nums text-muted-foreground">
                    {issue.count > 1 &&
                      `${t('ops.broadcast.issue.times', { count: issue.count })} · `}
                    {t('ops.broadcast.ago', { duration: duration(ago) })}
                  </span>
                </div>
                {issue.detail && (
                  <details className="pl-5.5">
                    <summary className="cursor-pointer text-xs text-muted-foreground">
                      {t('ops.broadcast.issue.detail')}
                    </summary>
                    <pre className="mt-1 max-h-48 overflow-auto whitespace-pre-wrap break-all rounded bg-muted p-2 font-mono text-xs">
                      {issue.detail}
                    </pre>
                  </details>
                )}
              </li>
            );
          })}
        </ul>
      </td>
    </tr>
  );
}

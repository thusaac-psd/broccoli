import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import {
  loadedData,
  pollInterval,
  useQueryState,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SUBMISSION_VIEW_ALL } from '@broccoli/web-sdk/permissions';
import { getStatusLabel } from '@broccoli/web-sdk/submission';
import { EmptyState, PaginatedList, QueryView } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ArrowUpRight, CheckCircle2, Lock } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import type { QueueEntry, QueuePhase } from '@/features/system/types';

import { PAGE_SIZE, useFilteredPage, usePageInRange } from '../paging';
import { useDebounced } from '../use-debounced';
import { useDuration } from '../use-duration';
import { Chip, SearchBox } from './OpsFilters';

/**
 * Each judgement and code run in the judging queue: what waits and why it
 * is not judged yet, and what is being judged, by which server and for how
 * long. The longest first, so a stuck entry is the first row.
 */
export function QueuePanel() {
  const { t } = useTranslation();
  const { user } = useAuth();
  if (!user?.permissions.includes(SUBMISSION_VIEW_ALL)) {
    return (
      <EmptyState icon={<Lock className="mx-auto mb-2 h-6 w-6" aria-hidden />}>
        {t('ops.errors.noPermission')}
      </EmptyState>
    );
  }
  return <Queue />;
}

function Queue() {
  const { t } = useTranslation();
  const [search, setSearch] = useState('');
  const [phase, setPhase] = useState<QueuePhase>('waiting');
  const q = useDebounced(search.trim());
  const [page, setPage] = useFilteredPage(JSON.stringify([q, phase]));
  const query = useJudgingQueue({ q, phase, page });
  const loaded = loadedData(useQueryState(query));
  usePageInRange(page, loaded?.pagination.total_pages, setPage);

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-3">
        <SearchBox
          value={search}
          onChange={setSearch}
          label={t('ops.queue.search')}
        />
        <div className="flex flex-wrap gap-2">
          <Chip
            pressed={phase === 'waiting'}
            onClick={() => setPhase('waiting')}
            label={t('ops.queue.waiting')}
            figure={loaded ? String(loaded.waiting) : undefined}
          />
          <Chip
            pressed={phase === 'running'}
            onClick={() => setPhase('running')}
            label={t('ops.queue.running')}
            figure={loaded ? String(loaded.running) : undefined}
          />
        </div>
      </div>
      <QueryView
        query={query}
        isEmpty={(data) => data.pagination.total === 0}
        empty={
          <EmptyState
            icon={
              <CheckCircle2
                className="mx-auto mb-2 h-6 w-6 text-emerald-600"
                aria-hidden
              />
            }
          >
            {q
              ? t('ops.queue.noMatch')
              : phase === 'waiting'
                ? t('ops.queue.emptyWaiting')
                : t('ops.queue.emptyRunning')}
          </EmptyState>
        }
      >
        {(data) => (
          <PaginatedList
            items={data.entries}
            pagination={data.pagination}
            onPageChange={setPage}
            loading={query.isFetching}
          >
            {(entries) => (
              <ul className="divide-y rounded-lg border bg-card">
                {entries.map((e) => (
                  <QueueRow key={`${e.kind}-${e.id}`} entry={e} />
                ))}
              </ul>
            )}
          </PaginatedList>
        )}
      </QueryView>
    </div>
  );
}

function useJudgingQueue(filter: {
  q: string;
  phase: QueuePhase;
  page: number;
}) {
  const apiClient = useApiClient();
  const { q, phase, page } = filter;
  return useQuery({
    queryKey: ['ops', 'queue', { q, phase, page }],
    refetchInterval: pollInterval(5_000),
    placeholderData: (previous) => previous,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/system/queue', {
        params: {
          query: { q: q || undefined, phase, page, per_page: PAGE_SIZE },
        },
      });
      if (error) throw error;
      return data;
    },
  });
}

const TAG = 'rounded border px-1.5 py-0.5 text-xs';

function QueueRow({ entry: e }: { entry: QueueEntry }) {
  const { t } = useTranslation();
  const duration = useDuration();
  const problem = e.problem_label
    ? `${e.problem_label} · ${e.problem_title}`
    : e.problem_title;
  const href =
    e.submission_id == null
      ? null
      : e.contest_id == null
        ? `/submissions/${e.submission_id}`
        : `/contests/${e.contest_id}/submissions/${e.submission_id}`;
  const running = e.running_secs != null;
  const scheduled = !running && e.waiting_secs < 0;

  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-1.5 px-3 py-2">
      <div className="min-w-0 flex-1 basis-64">
        <p className="flex flex-wrap items-baseline gap-x-2">
          <span className="font-medium">{e.user.display_name}</span>
          <span className="text-xs text-muted-foreground">
            {e.user.username}
          </span>
          <span className="text-sm">{problem}</span>
        </p>
        <p className="mt-0.5 text-xs text-muted-foreground">
          {e.contest_title ?? t('ops.errors.practice')}
          {' · '}
          {e.language}
          {' · '}
          {e.submission_id == null
            ? t('ops.queue.codeRun', { id: e.id })
            : t('ops.queue.submission', { id: e.submission_id })}
        </p>
      </div>
      <div className="flex flex-wrap items-center gap-1.5">
        {running && (
          <span className={`${TAG} text-muted-foreground`}>
            {getStatusLabel(e.status, t)}
          </span>
        )}
        {e.held && (
          <span
            className={`${TAG} border-amber-500/60 text-amber-800 dark:text-amber-300`}
          >
            {t('ops.queue.held')}
          </span>
        )}
        {e.parked && (
          <span className={`${TAG} border-destructive/50 text-destructive`}>
            {t('ops.queue.parked')}
          </span>
        )}
        {scheduled && (
          <span className={`${TAG} text-muted-foreground`}>
            {t('ops.queue.scheduled', { duration: duration(-e.waiting_secs) })}
          </span>
        )}
        {e.version != null && e.version > 1 && (
          <span className={`${TAG} text-muted-foreground`}>
            {t('ops.errors.rejudge', { version: e.version })}
          </span>
        )}
        {e.dispatch_retries > 0 && (
          <span className={`${TAG} text-muted-foreground`}>
            {t('ops.queue.retries', { count: e.dispatch_retries })}
          </span>
        )}
        {e.target_worker_id && (
          <span className={`${TAG} font-mono text-muted-foreground`}>
            {t('ops.queue.pinned', { worker: e.target_worker_id })}
          </span>
        )}
      </div>
      <div className="shrink-0 text-sm tabular-nums sm:w-40 sm:text-right">
        <p>
          {running
            ? t('ops.queue.runningFor', {
                duration: duration(e.running_secs ?? 0),
              })
            : t('ops.queue.waitingFor', {
                duration: duration(Math.max(e.waiting_secs, 0)),
              })}
        </p>
        {e.owner_server_id && (
          <p className="truncate font-mono text-xs text-muted-foreground">
            {e.owner_server_id}
          </p>
        )}
      </div>
      <div className="ml-auto shrink-0 text-right sm:ml-0 sm:w-16">
        {href && (
          <Link
            to={href}
            aria-label={t('ops.errors.openFor', { name: e.user.display_name })}
            className="inline-flex items-center gap-1 whitespace-nowrap text-sm font-medium text-primary hover:underline"
          >
            {t('ops.queue.open')}
            <ArrowUpRight className="h-3.5 w-3.5" aria-hidden />
          </Link>
        )}
      </div>
    </li>
  );
}

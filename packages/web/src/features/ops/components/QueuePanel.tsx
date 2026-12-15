import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import {
  SUBMISSION_VIEW_ALL,
  SYSTEM_ADMIN,
} from '@broccoli/web-sdk/permissions';
import { getStatusLabel } from '@broccoli/web-sdk/submission';
import { EmptyState, PaginatedList, QueryView } from '@broccoli/web-sdk/ui';
import { ArrowUpRight, CheckCircle2, Lock, X } from 'lucide-react';
import {
  type ReactNode,
  useCallback,
  useEffect,
  useRef,
  useState,
} from 'react';
import { Link, useSearchParams } from 'react-router';

import type { QueueEntry, QueuePhase } from '@/features/system/types';

import type { LogNode } from '../log-node';
import { logsHref } from '../ops-links';
import {
  LIVE_LIST,
  PAGE_SIZE,
  useFilteredPage,
  usePageInRange,
} from '../paging';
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
      <EmptyState icon={<Lock className="h-6 w-6" aria-hidden />}>
        {t('ops.errors.noPermission')}
      </EmptyState>
    );
  }
  return <Queue />;
}

function Queue() {
  const { t } = useTranslation();
  // The filters live in the page's URL, so another tab, an alert or a hold
  // links straight to what it is about, and a reload keeps them.
  const [params, setParams] = useSearchParams();
  const phase: QueuePhase =
    params.get('phase') === 'running' ? 'running' : 'waiting';
  const problem = positiveId(params.get('problem'));
  const [search, setSearch] = useState(params.get('q') ?? '');
  const q = useDebounced(search.trim());
  const setParam = useCallback(
    (key: string, value: string | null) =>
      setParams(
        (current) => {
          const next = new URLSearchParams(current);
          if (value) next.set(key, value);
          else next.delete(key);
          return next;
        },
        { replace: true, preventScrollReset: true },
      ),
    [setParams],
  );
  // Only a change of the search itself writes it: the tab being left drops
  // it from the URL, and that must not write it back.
  const written = useRef(q);
  useEffect(() => {
    if (written.current === q) return;
    written.current = q;
    setParam('q', q || null);
  }, [q, setParam]);
  const [page, setPage] = useFilteredPage(JSON.stringify([q, phase, problem]));
  const query = useJudgingQueue({ q, phase, problem, page });
  const loaded = loadedData(useQueryState(query));
  usePageInRange(page, loaded?.pagination.total_pages, setPage);
  const problemTitle = loaded?.entries.find(
    (e) => e.problem_id === problem,
  )?.problem_title;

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
            onClick={() => setParam('phase', null)}
            label={t('ops.queue.waiting')}
            figure={loaded ? String(loaded.waiting) : undefined}
          />
          <Chip
            pressed={phase === 'running'}
            onClick={() => setParam('phase', 'running')}
            label={t('ops.queue.running')}
            figure={loaded ? String(loaded.running) : undefined}
          />
          {problem != null && (
            <button
              type="button"
              onClick={() => setParam('problem', null)}
              aria-label={t('ops.queue.clearProblem')}
              className="inline-flex max-w-64 items-center gap-1 rounded-full border border-primary px-3 py-1 text-xs font-medium hover:bg-muted focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring"
            >
              <span className="truncate">
                {t('ops.queue.problemFilter', {
                  problem: problemTitle ?? `#${problem}`,
                })}
              </span>
              <X className="h-3.5 w-3.5 shrink-0" aria-hidden />
            </button>
          )}
        </div>
      </div>
      <QueryView
        query={query}
        isEmpty={(data) => data.pagination.total === 0}
        empty={
          <EmptyState
            icon={
              <CheckCircle2 className="h-6 w-6 text-emerald-600" aria-hidden />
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

/** A positive whole number from a URL parameter, else none. */
function positiveId(value: string | null): number | null {
  const id = Number(value);
  return Number.isInteger(id) && id > 0 ? id : null;
}

function useJudgingQueue(filter: {
  q: string;
  phase: QueuePhase;
  problem: number | null;
  page: number;
}) {
  const apiClient = useApiClient();
  const { q, phase, problem, page } = filter;
  return useLiveQuery({
    queryKey: ['ops', 'queue', { q, phase, problem, page }],
    pace: 5_000,
    live: {
      pollOnly:
        'a submission moves through the queue as workers claim and judge it, and its wait grows with time',
    },
    ...LIVE_LIST,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/system/queue', {
        params: {
          query: {
            q: q || undefined,
            phase,
            problem_id: problem ?? undefined,
            page,
            per_page: PAGE_SIZE,
          },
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
          <NodeLink
            node={{ role: 'worker', id: e.target_worker_id }}
            className={`${TAG} font-mono text-muted-foreground`}
          >
            {t('ops.queue.pinned', { worker: e.target_worker_id })}
          </NodeLink>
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
          <NodeLink
            node={{ role: 'server', id: e.owner_server_id }}
            className="block truncate font-mono text-xs text-muted-foreground"
          >
            {e.owner_server_id}
          </NodeLink>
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

/** A server or worker named in a row: a link to its log for whoever may read
 * logs, plain text for anyone else. */
function NodeLink({
  node,
  className,
  children,
}: {
  node: LogNode;
  className: string;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const { user } = useAuth();
  if (!user?.permissions.includes(SYSTEM_ADMIN)) {
    return <span className={className}>{children}</span>;
  }
  return (
    <Link
      to={logsHref(node)}
      title={t('ops.queue.openLog')}
      className={`${className} hover:text-primary hover:underline`}
    >
      {children}
    </Link>
  );
}

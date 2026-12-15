import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SITE_CHANNEL, useLiveQuery } from '@broccoli/web-sdk/live';
import { SUBMISSION_VIEW_ALL } from '@broccoli/web-sdk/permissions';
import {
  EmptyState,
  FilterBar,
  PaginatedList,
  QueryView,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { ArrowUpRight, CheckCircle2, Lock } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import type { SystemErrorEntry } from '@/features/system/types';

import {
  LIVE_LIST,
  PAGE_SIZE,
  useFilteredPage,
  usePageInRange,
} from '../paging';
import { useDebounced } from '../use-debounced';
import {
  Chip,
  DEFAULT_WINDOW,
  SearchBox,
  type Window,
  WindowSelect,
} from './OpsFilters';

const ERRORS_POLL_MS = 10_000;

/** The code an error that recorded none is listed under (as the server
 * filters it). */
const UNKNOWN = 'UNKNOWN';

/**
 * Every system error in a window: who it hit, on which problem, what the
 * judge said, and whether the contestant sees it or it is being retried.
 * The codes on top say at a glance whether one cause hits everyone.
 */
export function SystemErrorsPanel() {
  const { t } = useTranslation();
  const { user } = useAuth();
  const canView = !!user?.permissions.includes(SUBMISSION_VIEW_ALL);
  if (!canView) {
    return (
      <EmptyState icon={<Lock className="h-6 w-6" aria-hidden />}>
        {t('ops.errors.noPermission')}
      </EmptyState>
    );
  }
  return <Errors />;
}

function Errors() {
  const { t } = useTranslation();
  const [search, setSearch] = useState('');
  const [code, setCode] = useState<string | null>(null);
  const [since, setSince] = useState<Window>(DEFAULT_WINDOW);
  const q = useDebounced(search.trim());

  const [page, setPage] = useFilteredPage(JSON.stringify([q, since, code]));
  const query = useSystemErrors({ q, since, code, page });
  const loaded = loadedData(useQueryState(query));
  usePageInRange(page, loaded?.pagination.total_pages, setPage);
  // The server counts every code, whichever is picked, the most first.
  const counted = loaded?.codes ?? [];
  // A picked code stays on show, so the filter can always be cleared.
  const codes =
    code === null || counted.some((c) => c.code === code)
      ? counted
      : [...counted, { code, count: 0 }];

  return (
    <div className="space-y-3">
      <FilterBar
        search={<SearchBox value={search} onChange={setSearch} />}
        active={since !== DEFAULT_WINDOW || code !== null}
        onClear={() => {
          setSince(DEFAULT_WINDOW);
          setCode(null);
        }}
      >
        <WindowSelect value={since} onChange={setSince} />
      </FilterBar>
      {codes.length > 0 && (
        <div className="flex flex-wrap gap-2">
          <Chip
            pressed={code === null}
            onClick={() => setCode(null)}
            label={t('ops.errors.allCodes')}
          />
          {codes.map((c) => (
            <Chip
              key={c.code}
              pressed={code === c.code}
              onClick={() => setCode(code === c.code ? null : c.code)}
              label={c.code}
              figure={String(c.count)}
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
              <CheckCircle2 className="h-6 w-6 text-emerald-600" aria-hidden />
            }
          >
            {t('ops.errors.empty')}
          </EmptyState>
        }
      >
        {(data) => (
          <PaginatedList
            items={data.errors}
            pagination={data.pagination}
            onPageChange={setPage}
            loading={query.isFetching}
          >
            {(errors) => (
              <ul className="divide-y rounded-lg border bg-card">
                {errors.map((e) => (
                  <ErrorRow key={e.judgement_id} entry={e} />
                ))}
              </ul>
            )}
          </PaginatedList>
        )}
      </QueryView>
    </div>
  );
}

function useSystemErrors(filter: {
  q: string;
  since: Window;
  code: string | null;
  page: number;
}) {
  const apiClient = useApiClient();
  const { q, since, code, page } = filter;
  return useLiveQuery({
    queryKey: ['ops', 'system-errors', { q, since, code, page }],
    pace: ERRORS_POLL_MS,
    // A system error is a submission's result: whoever may read every
    // submission (as this list needs) hears each one made or judged, and
    // every page reads again, no more often than it polled.
    live: {
      channel: SITE_CHANNEL,
      topics: 'submissions',
      invalidates: ['ops', 'system-errors'],
      minIntervalMs: ERRORS_POLL_MS,
    },
    ...LIVE_LIST,
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/admin/system/system-errors',
        {
          params: {
            query: {
              q: q || undefined,
              since_minutes: since,
              code: code ?? undefined,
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

function ErrorRow({ entry: e }: { entry: SystemErrorEntry }) {
  const { t } = useTranslation();
  const href =
    e.contest_id == null
      ? `/submissions/${e.submission_id}`
      : `/contests/${e.contest_id}/submissions/${e.submission_id}`;
  const problem = e.problem_label
    ? `${e.problem_label} · ${e.problem_title}`
    : e.problem_title;

  return (
    <li className="flex flex-wrap items-start gap-x-4 gap-y-2 px-4 py-3">
      <div className="min-w-0 flex-1 basis-64">
        <p className="flex flex-wrap items-baseline gap-x-2">
          <span className="font-medium">{e.user.display_name}</span>
          <span className="text-sm">{problem}</span>
        </p>
        <p className="mt-0.5 text-xs text-muted-foreground">
          {e.contest_title ?? t('ops.errors.practice')}
          {' · '}
          <Timestamp value={e.at} format="relative" />
        </p>
      </div>
      <div className="min-w-0 flex-[2] basis-72">
        <p className="flex flex-wrap items-center gap-1.5">
          <span className="rounded bg-muted px-1.5 py-0.5 font-mono text-xs">
            {e.error_code ?? UNKNOWN}
          </span>
          {e.stands ? (
            <span className="rounded border border-destructive/50 px-1.5 py-0.5 text-xs font-medium text-destructive">
              {t('ops.errors.stands')}
            </span>
          ) : (
            <span className="rounded border px-1.5 py-0.5 text-xs text-muted-foreground">
              {t('ops.errors.retrying')}
            </span>
          )}
          {e.version > 1 && (
            <span className="rounded border px-1.5 py-0.5 text-xs text-muted-foreground">
              {t('ops.errors.rejudge', { version: e.version })}
            </span>
          )}
        </p>
        <p className="mt-1 line-clamp-3 text-sm break-words text-muted-foreground">
          {e.error_message || t('ops.errors.noMessage')}
        </p>
      </div>
      <Link
        to={href}
        aria-label={t('ops.errors.openFor', { name: e.user.display_name })}
        className="inline-flex shrink-0 items-center gap-1 text-sm font-medium text-primary hover:underline"
      >
        {t('ops.errors.open')}
        <ArrowUpRight className="h-3.5 w-3.5" aria-hidden />
      </Link>
    </li>
  );
}

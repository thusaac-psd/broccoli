import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import {
  loadedData,
  pollInterval,
  useQueryState,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SUBMISSION_VIEW_ALL } from '@broccoli/web-sdk/permissions';
import { EmptyState, QueryView, Timestamp } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ArrowUpRight, CheckCircle2, Lock } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import type { SystemErrorEntry } from '@/features/system/types';

import { useDebounced } from '../use-debounced';
import {
  Chip,
  SearchBox,
  ShowMore,
  useShowMore,
  type Window,
  WindowSelect,
} from './OpsFilters';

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
      <EmptyState icon={<Lock className="mx-auto mb-2 h-6 w-6" aria-hidden />}>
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
  const [since, setSince] = useState<Window>(60);
  const q = useDebounced(search.trim());

  // Every code, for the chips; and, once a chip is pressed, that code
  // alone from the server, so it is never lost behind the newest 200.
  const all = useSystemErrors(q, since, null);
  const one = useSystemErrors(q, since, code);
  const allState = useQueryState(all);
  const query = code === null ? all : one;

  const codes = new Map<string, number>();
  for (const e of loadedData(allState)?.errors ?? []) {
    const c = e.error_code ?? UNKNOWN;
    codes.set(c, (codes.get(c) ?? 0) + 1);
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-3">
        <SearchBox value={search} onChange={setSearch} />
        <WindowSelect value={since} onChange={setSince} />
      </div>
      {codes.size > 0 && (
        <div className="flex flex-wrap gap-2">
          <Chip
            pressed={code === null}
            onClick={() => setCode(null)}
            label={t('ops.errors.allCodes')}
          />
          {[...codes]
            .sort((a, b) => b[1] - a[1])
            .map(([c, n]) => (
              <Chip
                key={c}
                pressed={code === c}
                onClick={() => setCode(code === c ? null : c)}
                label={c}
                figure={String(n)}
              />
            ))}
        </div>
      )}
      <QueryView
        query={query}
        isEmpty={(data) => data.errors.length === 0}
        empty={
          <EmptyState
            icon={
              <CheckCircle2
                className="mx-auto mb-2 h-6 w-6 text-emerald-600"
                aria-hidden
              />
            }
          >
            {t('ops.errors.empty')}
          </EmptyState>
        }
      >
        {(data) => (
          <>
            <ErrorList key={code ?? 'all'} errors={data.errors} />
            {data.truncated && (
              <p className="mt-2 text-xs text-muted-foreground">
                {t('ops.truncated')}
              </p>
            )}
          </>
        )}
      </QueryView>
    </div>
  );
}

function useSystemErrors(q: string, since: Window, code: string | null) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: ['ops', 'system-errors', { q, since, code }],
    refetchInterval: pollInterval(10_000),
    placeholderData: (previous) => previous,
    queryFn: async () => {
      const { data, error } = await apiClient.GET(
        '/admin/system/system-errors',
        {
          params: {
            query: {
              q: q || undefined,
              since_minutes: since,
              code: code ?? undefined,
            },
          },
        },
      );
      if (error) throw error;
      return data;
    },
  });
}

function ErrorList({ errors }: { errors: readonly SystemErrorEntry[] }) {
  const { visible, hidden, more, step } = useShowMore(errors, 50);
  return (
    <>
      <ul className="divide-y rounded-lg border bg-card">
        {visible.map((e) => (
          <ErrorRow key={e.judgement_id} entry={e} />
        ))}
      </ul>
      <ShowMore hidden={hidden} step={step} onClick={more} />
    </>
  );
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
        className="inline-flex shrink-0 items-center gap-1 text-sm font-medium text-primary hover:underline"
      >
        {t('ops.errors.open')}
        <ArrowUpRight className="h-3.5 w-3.5" aria-hidden />
      </Link>
    </li>
  );
}

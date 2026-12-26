import { useServerTable } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Input,
  PaginatedList,
  QueryErrorState,
  Skeleton,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Search } from 'lucide-react';
import { type ReactNode, useEffect, useRef, useState } from 'react';

import { balloonsLive, PER_PAGE } from '../lib/api';
import type { Page } from '../types';

/** How often a list asks for news: balloons wait seconds, not minutes. */
export const LIST_POLL_MS = 4_000;

/**
 * One server-paged list of the board, on the SDK's `useServerTable`: the
 * search box, the page, and reads when the balloons move (`balloonsLive`),
 * polling slowly meanwhile. Changing `scope` (the room, the order) goes to the
 * first page.
 */
export function useBalloonList<T>(
  contestId: number,
  queryKey: string[],
  fetch: (params: { q: string; page: number }) => Promise<Page<T>>,
  scope = '',
) {
  const table = useServerTable<T>({
    queryKey,
    fetchFn: (_client, params) =>
      fetch({ q: params.search?.trim() ?? '', page: params.page }),
    defaultPerPage: PER_PAGE,
    debounceMs: 250,
    poll: { everyMs: LIST_POLL_MS, live: balloonsLive(contestId) },
  });
  const [lastScope, setLastScope] = useState(scope);
  if (lastScope !== scope) {
    setLastScope(scope);
    table.setPage(1);
  }
  return table;
}

export type BalloonList<T> = ReturnType<typeof useBalloonList<T>>;

/**
 * Whether a list of `total` rows needs a search box: once it runs past a
 * page, or while something is typed.
 */
export function searchable(total: number, text: string): boolean {
  return text !== '' || total > PER_PAGE;
}

/** Finds a team by seat, room, name, username or problem. */
export function SearchBox({
  value,
  onChange,
  placeholder,
  className,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <div className={cn('relative min-w-48 flex-1', className)}>
      <Search
        className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground"
        aria-hidden
      />
      <Input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        aria-label={placeholder ?? t('balloons.search.placeholder')}
        placeholder={placeholder ?? t('balloons.search.placeholder')}
        className="h-10"
        // The host's input padding outranks a plugin's utility class, so the
        // room for the icon is set inline.
        style={{ paddingLeft: '2.25rem' }}
      />
    </div>
  );
}

/** Two or three views of one tab, one showing at a time. */
export function Segmented<T extends string>({
  value,
  onChange,
  options,
  label,
}: {
  value: T;
  onChange: (value: T) => void;
  options: { value: T; label: ReactNode }[];
  label: string;
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className="inline-flex h-10 shrink-0 items-center rounded-md bg-muted p-1"
    >
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          aria-pressed={value === o.value}
          onClick={() => onChange(o.value)}
          className={cn(
            'inline-flex h-8 items-center gap-1.5 rounded px-3 text-sm font-medium text-muted-foreground',
            value === o.value && 'bg-background text-foreground shadow-sm',
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

/** A count beside a label, hidden at zero. */
export function Count({
  count,
  tone = 'muted',
}: {
  count: number;
  tone?: 'muted' | 'primary' | 'danger';
}) {
  if (count === 0) return null;
  return (
    <span
      className={cn(
        'rounded-full px-1.5 text-xs font-semibold tabular-nums',
        tone === 'muted' && 'bg-foreground/10',
        tone === 'primary' && 'bg-primary-solid text-primary-solid-foreground',
        tone === 'danger' && 'bg-red-600 text-white',
      )}
    >
      {count}
    </span>
  );
}

/**
 * One server-paged list: rows in one bordered column, the pager under it,
 * and a short line when there is nothing to show.
 */
export function PagedRows<T>({
  list,
  empty,
  children,
}: {
  list: BalloonList<T>;
  empty: ReactNode;
  children: (row: T) => ReactNode;
}) {
  const top = useRef<HTMLDivElement>(null);
  const { view, pagination, page, setPage, isFetching } = list;
  // A page that emptied (its last rows were taken) comes back as the last
  // one; follow it once the answer for this page is in, not while the page
  // before still shows.
  const loaded = view.status === 'data' || view.status === 'empty';
  const served = loaded && !isFetching ? pagination.page : undefined;
  useEffect(() => {
    if (served !== undefined && served < page) setPage(served);
  }, [served, page, setPage]);

  if (view.status === 'error') return <QueryErrorState state={view} />;
  if (view.status === 'idle' || view.status === 'loading') {
    return (
      <div className="flex flex-col gap-2" aria-busy>
        {Array.from({ length: 4 }, (_, i) => (
          <Skeleton key={i} className="h-14 w-full" />
        ))}
      </div>
    );
  }
  if (view.status === 'empty') {
    return (
      <p className="rounded-lg border border-dashed px-3 py-8 text-center text-sm text-muted-foreground">
        {empty}
      </p>
    );
  }
  return (
    <div ref={top} className="scroll-mt-4">
      <PaginatedList
        items={view.data}
        pagination={pagination}
        onPageChange={(next) => {
          setPage(next);
          // The next page starts at its first row, not where the pager was.
          top.current?.scrollIntoView({ block: 'start' });
        }}
        loading={pagination.page !== page}
      >
        {(rows) => (
          <ul className="divide-y overflow-hidden rounded-lg border bg-card">
            {rows.map(children)}
          </ul>
        )}
      </PaginatedList>
    </div>
  );
}

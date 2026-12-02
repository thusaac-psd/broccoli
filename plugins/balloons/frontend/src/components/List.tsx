import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Input, PaginatedList, Skeleton } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import type { UseQueryResult } from '@tanstack/react-query';
import { Search } from 'lucide-react';
import { type ReactNode, useEffect, useRef, useState } from 'react';

import { PER_PAGE } from '../lib/api';
import type { Page } from '../types';

/** `value`, once it has stopped changing for `ms`. */
export function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);
  return settled;
}

/**
 * The search box and the page of one list. Typing or changing `scope` (the
 * room) goes back to the first page.
 */
export function useListState(scope: string) {
  const [text, setText] = useState('');
  const q = useDebounced(text.trim(), 250);
  const [page, setPage] = useState(1);
  const [last, setLast] = useState({ q, scope });
  if (last.q !== q || last.scope !== scope) {
    setLast({ q, scope });
    setPage(1);
  }
  return { text, setText, q, page, setPage };
}

/**
 * Whether a list of `total` rows needs a search box: once it runs past a
 * page, or while something is typed.
 */
export function searchable(total: number, text: string): boolean {
  return text !== '' || total > PER_PAGE;
}

/** Finds a team by seat, name or username. */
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
    <div className={cn('relative min-w-0 flex-1', className)}>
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
      role="radiogroup"
      aria-label={label}
      className="inline-flex h-10 shrink-0 items-center rounded-md bg-muted p-1"
    >
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value}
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
        tone === 'primary' && 'bg-primary text-primary-foreground',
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
  query,
  onPageChange,
  empty,
  children,
}: {
  query: UseQueryResult<Page<T>>;
  onPageChange: (page: number) => void;
  empty: ReactNode;
  children: (row: T) => ReactNode;
}) {
  const { t } = useTranslation();
  const top = useRef<HTMLDivElement>(null);
  const page = query.data;
  // A page that emptied (its last rows were taken) reads as the last one.
  const served = page?.pagination.page;
  useEffect(() => {
    if (served !== undefined) onPageChange(served);
  }, [served, onPageChange]);

  if (!page) {
    if (query.isError) {
      return (
        <p className="rounded-lg border px-3 py-6 text-center text-sm text-muted-foreground">
          {t('balloons.page.loadFailed')}
        </p>
      );
    }
    return (
      <div className="flex flex-col gap-2" aria-busy>
        {Array.from({ length: 4 }, (_, i) => (
          <Skeleton key={i} className="h-14 w-full" />
        ))}
      </div>
    );
  }
  if (page.data.length === 0) {
    return (
      <p className="rounded-lg border border-dashed px-3 py-8 text-center text-sm text-muted-foreground">
        {empty}
      </p>
    );
  }
  return (
    <div ref={top} className="scroll-mt-4">
      <PaginatedList
        items={page.data}
        pagination={page.pagination}
        onPageChange={(next) => {
          onPageChange(next);
          // The next page starts at its first row, not where the pager was.
          top.current?.scrollIntoView({ block: 'start' });
        }}
        loading={query.isPlaceholderData}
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

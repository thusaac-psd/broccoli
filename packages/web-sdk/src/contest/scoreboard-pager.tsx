import { Search } from 'lucide-react';
import { type ReactNode, useDeferredValue, useId, useState } from 'react';

import { useAuth } from '@/auth';
import { useTranslation } from '@/i18n';
import { Input } from '@/ui/input';
import { PaginatedList } from '@/ui/paginated-list';

/** What a scoreboard's table draws for one page of a [`ScoreboardPager`]. */
export interface ScoreboardPage<T> {
  /** The entries of this page, in board order. */
  rows: readonly T[];
  /**
   * The viewer's own entry when it is not on this page, to draw pinned
   * above the page's rows, so a contestant never loses sight of their row.
   */
  pinned: T | null;
  /** Whether an entry is the viewer's own. */
  isViewer: (row: T) => boolean;
  /**
   * The id of the "Your row" description: set it as `aria-describedby` on
   * the viewer's row. The pager renders the text itself.
   */
  viewerDescriptionId: string;
}

/**
 * A scoreboard that stays usable at any size: `pageSize` entries a page, a
 * search over each entry's names, and the viewer's own entry pinned above a
 * page it is not on. A board with no more than one page shows no search.
 */
export function ScoreboardPager<T>({
  rows,
  userId,
  names,
  pageSize = 50,
  children,
}: {
  rows: readonly T[];
  /** The account an entry belongs to, matched against the viewer's. */
  userId: (row: T) => number;
  /** The names a search matches: a username, a display name, a team. */
  names: (row: T) => readonly (string | null | undefined)[];
  pageSize?: number;
  children: (page: ScoreboardPage<T>) => ReactNode;
}) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const viewerDescriptionId = useId();
  const [query, setQuery] = useState('');
  const needle = useDeferredValue(query).trim().toLowerCase();
  const isViewer = (row: T) => user != null && userId(row) === user.id;
  const own = rows.find(isViewer) ?? null;
  const filtered = needle
    ? rows.filter((row) =>
        names(row).some((name) => name?.toLowerCase().includes(needle)),
      )
    : rows;

  return (
    <div className="space-y-2">
      {rows.length > pageSize && (
        <div className="relative max-w-xs">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            type="search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t('ranking.find')}
            aria-label={t('ranking.find')}
            className="h-8 pl-8 text-sm"
          />
        </div>
      )}
      <span id={viewerDescriptionId} hidden>
        {t('ranking.yourRow')}
      </span>
      {filtered.length === 0 ? (
        <p className="py-8 text-center text-sm text-muted-foreground">
          {t('ranking.noMatch', { query: query.trim() })}
        </p>
      ) : (
        <PaginatedList key={needle} items={filtered} pageSize={pageSize}>
          {(page) =>
            children({
              rows: page,
              pinned: !needle && own && !page.includes(own) ? own : null,
              isViewer,
              viewerDescriptionId,
            })
          }
        </PaginatedList>
      )}
    </div>
  );
}

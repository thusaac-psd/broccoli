import { Search } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';

import { useAuth } from '@/auth';
import { type BoardView, nextBoardView } from '@/contest/board-view';
import type {
  ScoreboardPageBody,
  ScoreboardPaging,
} from '@/contest/scoreboard-paging';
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
 * A scoreboard the server pages, usable at any size: a page of entries, a
 * search over the entries' names once the board outgrows a page, and the
 * viewer's own entry pinned above a page it is not on. `empty` shows when
 * the board has no entries at all.
 */
export function ScoreboardPager<T>({
  paging,
  rows,
  body,
  userId,
  loading = false,
  empty,
  children,
}: {
  paging: ScoreboardPaging;
  /** The page's entries. */
  rows: readonly T[];
  body: ScoreboardPageBody<T>;
  /** The account an entry belongs to, matched against the viewer's. */
  userId: (row: T) => number;
  /** Whether another page is on its way: the page buttons wait for it. */
  loading?: boolean;
  empty: ReactNode;
  children: (page: ScoreboardPage<T>) => ReactNode;
}) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const viewerDescriptionId = useId();
  const isViewer = (row: T) => user != null && userId(row) === user.id;
  const { pagination, pinned } = body;
  const [view, setView] = useState<BoardView>(() => ({
    page: pagination.page,
    version: body.list_version,
    moved: false,
  }));
  const next = nextBoardView(view, pagination.page, body.list_version);
  if (next !== view) setView(next);
  const searching = paging.query !== '';
  if (!searching && paging.search === '' && pagination.total === 0) {
    return <>{empty}</>;
  }
  const own = pinned && !rows.some(isViewer) && !searching ? pinned : null;

  return (
    <div className="space-y-2">
      {(searching ||
        paging.search !== '' ||
        pagination.total > pagination.per_page) && (
        <div className="relative max-w-xs">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            type="search"
            value={paging.search}
            onChange={(event) => paging.setSearch(event.target.value)}
            placeholder={t('ranking.find')}
            aria-label={t('ranking.find')}
            className="h-8 pl-8 text-sm"
          />
        </div>
      )}
      <span id={viewerDescriptionId} hidden>
        {t('ranking.yourRow')}
      </span>
      {next.moved && (
        <p role="status" className="text-xs text-muted-foreground">
          {t('ranking.boardMoved')}
        </p>
      )}
      {pagination.total === 0 ? (
        <p className="py-8 text-center text-sm text-muted-foreground">
          {t('ranking.noMatch', { query: paging.query })}
        </p>
      ) : (
        <PaginatedList
          items={rows}
          pagination={pagination}
          onPageChange={paging.setPage}
          loading={loading}
        >
          {(page) =>
            children({
              rows: page,
              pinned: own,
              isViewer,
              viewerDescriptionId,
            })
          }
        </PaginatedList>
      )}
    </div>
  );
}

import { type ReactNode, useId, useState } from 'react';

import { useAuth } from '@/auth';
import { type BoardView, nextBoardView } from '@/contest/board-view';
import type {
  ScoreboardPageBody,
  ScoreboardPaging,
} from '@/contest/scoreboard-paging';
import { useTranslation } from '@/i18n';
import { PaginatedList } from '@/ui/paginated-list';
import { SearchInput } from '@/ui/search-input';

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

/** A board this long offers a search box, so a team is found without scrolling. */
const SEARCH_FROM = 10;

/**
 * A scoreboard the server pages, usable at any size: a page of entries, a
 * search over the entries' names once the board runs past ten rows, and the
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
        pagination.total > SEARCH_FROM) && (
        <SearchInput
          type="search"
          value={paging.search}
          onChange={paging.setSearch}
          placeholder={t('ranking.find')}
          className="max-w-xs"
        />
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

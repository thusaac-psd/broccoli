import {
  type ColumnDef,
  flexRender,
  getCoreRowModel,
  useReactTable,
} from '@tanstack/react-table';
import { ArrowDown, ArrowUp, ArrowUpDown } from 'lucide-react';
import { useMemo, useState } from 'react';
import { toast } from 'sonner';

import { type ApiClient, useApiClient } from '@/api';
import type {
  ControlledServerTableState,
  PaginationMeta,
  ServerTablePoll,
  ServerTableResponse,
} from '@/hooks/use-server-table';
import { useServerTable } from '@/hooks/use-server-table';
import { useTranslation } from '@/i18n';
import { BulkActionBar } from '@/ui/bulk-action-bar';
import { Checkbox } from '@/ui/checkbox';
import { FilterBar } from '@/ui/filter-bar';
import { Pager } from '@/ui/pager';
import { QueryErrorState, RefreshFailedNotice } from '@/ui/query-view';
import { SearchInput } from '@/ui/search-input';
import { Skeleton } from '@/ui/skeleton';
import { TABLE_HEAD_CELL, TABLE_HEAD_ROW } from '@/ui/table-styles';
import { cn } from '@/utils';

/** A checkbox with its own accessible name, for picking table rows. */
function RowCheckbox({
  'aria-label': label,
  checked,
  indeterminate = false,
  disabled = false,
  onChange,
}: {
  'aria-label': string;
  checked: boolean;
  indeterminate?: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  // In a box of its own, so it centres on the row instead of sitting on
  // the text baseline.
  return (
    <div className="flex items-center">
      <Checkbox
        aria-label={label}
        checked={indeterminate ? 'indeterminate' : checked}
        disabled={disabled}
        onCheckedChange={(next) => onChange(next === true)}
      />
    </div>
  );
}

// Re-export ColumnDef for consumers
export type { ColumnDef } from '@tanstack/react-table';

/** The most rows one request lists. */
const MAX_PER_PAGE = 100;

export type DataTableColumn<TData> = ColumnDef<TData, unknown> & {
  sortKey?: string;
  /**
   * Keeps the column at the end of the view while a table wider than the
   * screen scrolls under it: for a row's actions, which are out of reach
   * otherwise.
   */
  pinEnd?: boolean;
};

/** A pinned cell covers what scrolls under it, fading in at its edge. */
const PIN_END =
  'sticky right-0 z-[1] before:pointer-events-none before:absolute before:inset-y-0 before:right-full before:w-4 before:bg-linear-to-l before:from-background before:to-transparent';

/** Rows picked for a bulk action, kept by the caller across pages. */
export interface DataTableSelection<TData> {
  getRowId: (row: TData) => string | number;
  selected: ReadonlySet<string | number>;
  onSelectedChange: (next: ReadonlySet<string | number>) => void;
  /** A row that may not be picked, such as the viewer's own account. */
  isSelectable?: (row: TData) => boolean;
}

export interface DataTableProps<TData> {
  columns: DataTableColumn<TData>[];
  queryKey: readonly (string | number)[];
  fetchFn: (
    api: ApiClient,
    params: {
      page: number;
      per_page: number;
      search?: string;
      sort_by?: string;
      sort_order?: 'asc' | 'desc';
    },
  ) => Promise<ServerTableResponse<TData>>;
  searchable?: boolean;
  searchPlaceholder?: string;
  defaultPerPage?: number;
  defaultSortBy?: string;
  defaultSortOrder?: 'asc' | 'desc';
  emptyMessage?: string;
  /** The list's filters, beside the search box. */
  toolbar?: React.ReactNode;
  /** A filter in `toolbar` is set, so "Clear filters" is offered. */
  filtersActive?: boolean;
  /** Resets every filter in `toolbar`; the search is cleared with it. */
  onClearFilters?: () => void;
  /** Actions on the list that are not filters, such as Create, at the end. */
  actions?: React.ReactNode;
  /** Keep the page current (`useServerTable`); read once otherwise. */
  poll?: ServerTablePoll;
  state?: ControlledServerTableState;
  onPageChange?: (page: number) => void;
  onSearchChange?: (search: string) => void;
  onSortChange?: (
    sortBy: string | undefined,
    sortOrder: 'asc' | 'desc',
  ) => void;
  /** Adds a checkbox to each row and one that picks the whole page. */
  selection?: DataTableSelection<TData>;
  /**
   * The actions on the selection. The table shows them in the shared
   * selection bar while anything is selected, which also offers to select
   * every row the search and filters match.
   */
  bulkActions?: React.ReactNode;
  /** Shown above the rows in place of the shared bar, for a list that
   * builds its own. */
  bulkBar?: React.ReactNode;
  /** Each row's accessible name for its checkbox, such as its title. */
  rowLabel?: (row: TData) => string;
  /**
   * `fixed` lays the columns out by their `size` alone, so no row's content,
   * page or open editor moves them: the unsized columns share what is left,
   * and the table scrolls sideways below the sum of the sizes. Cells clip
   * what overflows them, so give long text `truncate`.
   */
  layout?: 'auto' | 'fixed';
}

function SortIcon({
  column,
  currentSort,
  currentOrder,
}: {
  column: string;
  currentSort?: string;
  currentOrder: 'asc' | 'desc';
}) {
  if (currentSort !== column) {
    return <ArrowUpDown className="ml-1 h-3 w-3 opacity-40" />;
  }
  return currentOrder === 'asc' ? (
    <ArrowUp className="ml-1 h-3 w-3" />
  ) : (
    <ArrowDown className="ml-1 h-3 w-3" />
  );
}

function PaginationControls({
  pagination,
  page,
  setPage,
  isFetching,
}: {
  pagination: PaginationMeta;
  page: number;
  setPage: (p: number) => void;
  isFetching: boolean;
}) {
  const { total, total_pages } = pagination;
  const { t } = useTranslation();
  return (
    <Pager
      className="border-t"
      summary={
        <>
          {t('table.results', { count: total })}
          {isFetching && ` · ${t('table.loading')}`}
        </>
      }
      page={page}
      pageCount={total_pages}
      canPrevious={page > 1}
      canNext={page < total_pages}
      onFirst={() => setPage(1)}
      onPrevious={() => setPage(page - 1)}
      onNext={() => setPage(page + 1)}
      onLast={() => setPage(total_pages)}
    />
  );
}

export function DataTable<TData>({
  columns,
  queryKey,
  fetchFn,
  searchable = false,
  searchPlaceholder,
  defaultPerPage = 20,
  defaultSortBy,
  defaultSortOrder = 'desc',
  emptyMessage,
  toolbar,
  filtersActive = false,
  onClearFilters,
  actions,
  poll,
  state,
  onPageChange,
  onSearchChange,
  onSortChange,
  selection,
  bulkActions,
  bulkBar,
  rowLabel,
  layout = 'auto',
}: DataTableProps<TData>) {
  const fixed = layout === 'fixed';
  const { t } = useTranslation();
  const {
    data,
    params,
    view,
    pagination,
    isFetching,
    page,
    search,
    sortBy,
    sortOrder,
    setPage,
    setSearch,
    toggleSort,
  } = useServerTable<TData>({
    queryKey,
    fetchFn,
    defaultPerPage,
    defaultSortBy,
    defaultSortOrder,
    poll,
    state,
    onPageChange,
    onSearchChange,
    onSortChange,
  });

  const apiClient = useApiClient();
  const [selectingAll, setSelectingAll] = useState(false);
  /** Adds every row the search and filters match, on all pages. */
  async function selectAllMatching() {
    if (!selection) return;
    setSelectingAll(true);
    try {
      const next = new Set(selection.selected);
      for (let page = 1; ; page++) {
        const result = await fetchFn(apiClient, {
          ...params,
          page,
          per_page: MAX_PER_PAGE,
        });
        for (const row of result.data) {
          if (selection.isSelectable?.(row) ?? true)
            next.add(selection.getRowId(row));
        }
        if (page >= result.pagination.total_pages) break;
      }
      selection.onSelectedChange(next);
    } catch {
      toast.error(t('bulk.selectAllFailed'));
    } finally {
      setSelectingAll(false);
    }
  }
  const sharedBar =
    selection && bulkActions ? (
      <BulkActionBar
        selectedCount={selection.selected.size}
        matchingCount={selectingAll ? undefined : pagination.total}
        onSelectAllMatching={() => void selectAllMatching()}
        onClear={() => selection.onSelectedChange(new Set())}
      >
        {bulkActions}
      </BulkActionBar>
    ) : null;
  const shownBar =
    bulkBar ?? (sharedBar && selection?.selected.size ? sharedBar : null);

  const allColumns = useMemo<DataTableColumn<TData>[]>(() => {
    if (!selection) return columns;
    const selectable = (row: TData) => selection.isSelectable?.(row) ?? true;
    const pickColumn: DataTableColumn<TData> = {
      id: '__select',
      size: 40,
      header: ({ table }) => {
        const rows = table
          .getRowModel()
          .rows.map((r) => r.original)
          .filter(selectable);
        const ids = rows.map(selection.getRowId);
        const picked = ids.filter((id) => selection.selected.has(id)).length;
        return (
          <RowCheckbox
            aria-label={t('table.selectPage')}
            checked={ids.length > 0 && picked === ids.length}
            indeterminate={picked > 0 && picked < ids.length}
            disabled={ids.length === 0}
            onChange={(checked) => {
              const next = new Set(selection.selected);
              for (const id of ids) {
                if (checked) next.add(id);
                else next.delete(id);
              }
              selection.onSelectedChange(next);
            }}
          />
        );
      },
      cell: ({ row }) => {
        const id = selection.getRowId(row.original);
        return (
          <RowCheckbox
            aria-label={
              rowLabel
                ? t('table.selectRow', { name: rowLabel(row.original) })
                : t('table.selectRow', { name: String(id) })
            }
            checked={selection.selected.has(id)}
            disabled={!selectable(row.original)}
            onChange={(checked) => {
              const next = new Set(selection.selected);
              if (checked) next.add(id);
              else next.delete(id);
              selection.onSelectedChange(next);
            }}
          />
        );
      },
    };
    return [pickColumn, ...columns];
  }, [columns, selection, rowLabel, t]);

  const table = useReactTable({
    data,
    columns: allColumns,
    getCoreRowModel: getCoreRowModel(),
    manualPagination: true,
    manualSorting: true,
    rowCount: pagination.total,
  });

  return (
    <div className="rounded-md border">
      {(searchable || toolbar || actions) && (
        <FilterBar
          className="border-b p-3"
          search={
            searchable && (
              <SearchInput
                value={search}
                onChange={setSearch}
                placeholder={searchPlaceholder ?? t('table.search')}
              />
            )
          }
          active={filtersActive}
          onClear={() => onClearFilters?.()}
          actions={actions}
        >
          {toolbar}
        </FilterBar>
      )}

      {shownBar && <div className="border-b p-3">{shownBar}</div>}
      {(view.status === 'data' || view.status === 'empty') &&
        view.refreshError != null && (
          <RefreshFailedNotice retry={view.retry} className="m-3" />
        )}
      {/* Focusable, so a keyboard can scroll a table wider than the screen. */}
      <div className="overflow-x-auto" tabIndex={0}>
        <table
          className={cn('w-full text-sm', fixed && 'table-fixed')}
          style={fixed ? { minWidth: table.getTotalSize() } : undefined}
        >
          <thead>
            {table.getHeaderGroups().map((headerGroup) => (
              <tr key={headerGroup.id} className={TABLE_HEAD_ROW}>
                {headerGroup.headers.map((header) => {
                  const colDef = header.column
                    .columnDef as DataTableColumn<TData>;
                  const isSortable = !!colDef.sortKey;

                  return (
                    <th
                      key={header.id}
                      className={cn(
                        TABLE_HEAD_CELL,
                        isSortable &&
                          'cursor-pointer select-none hover:text-foreground transition-colors',
                        colDef.pinEnd &&
                          cn(
                            PIN_END,
                            'bg-[color-mix(in_oklab,hsl(var(--muted))_40%,hsl(var(--background)))]',
                          ),
                      )}
                      // A sized column keeps its size on a narrow screen:
                      // the table scrolls sideways instead of squeezing it.
                      style={
                        // Under the fixed layout an unsized column takes a
                        // share of what the sized ones leave.
                        (
                          fixed
                            ? header.column.columnDef.size !== undefined
                            : header.getSize() !== 150
                        )
                          ? {
                              width: header.getSize(),
                              minWidth: header.getSize(),
                            }
                          : undefined
                      }
                      onClick={
                        isSortable
                          ? () => toggleSort(colDef.sortKey!)
                          : undefined
                      }
                    >
                      <div className="flex items-center">
                        {header.isPlaceholder
                          ? null
                          : flexRender(
                              header.column.columnDef.header,
                              header.getContext(),
                            )}
                        {isSortable && (
                          <SortIcon
                            column={colDef.sortKey!}
                            currentSort={sortBy}
                            currentOrder={sortOrder}
                          />
                        )}
                      </div>
                    </th>
                  );
                })}
              </tr>
            ))}
          </thead>
          <tbody>
            {view.status === 'loading' || view.status === 'idle' ? (
              Array.from({ length: 5 }).map((_, i) => (
                <tr key={i} className="border-b">
                  {allColumns.map((_, j) => (
                    <td key={j} className="px-3 py-2">
                      <Skeleton className="h-4 w-full" />
                    </td>
                  ))}
                </tr>
              ))
            ) : view.status === 'error' ? (
              <tr>
                <td colSpan={allColumns.length}>
                  <QueryErrorState state={view} />
                </td>
              </tr>
            ) : table.getRowModel().rows.length === 0 ? (
              <tr>
                <td
                  colSpan={allColumns.length}
                  className="px-3 py-8 text-center text-muted-foreground"
                >
                  {emptyMessage ?? t('table.noResults')}
                </td>
              </tr>
            ) : (
              table.getRowModel().rows.map((row) => (
                <tr
                  key={row.id}
                  aria-selected={
                    selection
                      ? selection.selected.has(selection.getRowId(row.original))
                      : undefined
                  }
                  className="group/row border-b last:border-0 transition-colors hover:bg-muted/30 aria-selected:bg-primary/5"
                >
                  {row.getVisibleCells().map((cell) => (
                    <td
                      key={cell.id}
                      className={cn(
                        'px-3 py-1.5 [&_time]:whitespace-nowrap',
                        fixed && 'overflow-hidden',
                        (cell.column.columnDef as DataTableColumn<TData>)
                          .pinEnd &&
                          // The row's own tints, made opaque.
                          cn(
                            PIN_END,
                            'bg-background group-hover/row:bg-[color-mix(in_oklab,hsl(var(--muted))_30%,hsl(var(--background)))] group-aria-selected/row:bg-[color-mix(in_oklab,hsl(var(--primary))_5%,hsl(var(--background)))]',
                          ),
                      )}
                    >
                      {flexRender(
                        cell.column.columnDef.cell,
                        cell.getContext(),
                      )}
                    </td>
                  ))}
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>

      <PaginationControls
        pagination={pagination}
        page={page}
        setPage={setPage}
        isFetching={isFetching}
      />
    </div>
  );
}

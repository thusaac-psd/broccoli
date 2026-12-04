import {
  type ColumnDef,
  flexRender,
  getCoreRowModel,
  useReactTable,
} from '@tanstack/react-table';
import {
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  ChevronLeft,
  ChevronRight,
  ChevronsLeft,
  ChevronsRight,
  Search,
} from 'lucide-react';
import { useMemo } from 'react';

import type { ApiClient } from '@/api';
import type {
  ControlledServerTableState,
  PaginationMeta,
  ServerTableResponse,
} from '@/hooks/use-server-table';
import { useServerTable } from '@/hooks/use-server-table';
import { useTranslation } from '@/i18n';
import { Button } from '@/ui/button';
import { Input } from '@/ui/input';
import { QueryErrorState, RefreshFailedNotice } from '@/ui/query-view';
import { Skeleton } from '@/ui/skeleton';

/** A checkbox with its own accessible name, for picking table rows. */
function Checkbox({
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
  return (
    <input
      type="checkbox"
      aria-label={label}
      checked={checked}
      disabled={disabled}
      ref={(element) => {
        if (element) element.indeterminate = indeterminate;
      }}
      onChange={(event) => onChange(event.currentTarget.checked)}
      className="h-4 w-4 cursor-pointer rounded border-muted-foreground/40 accent-primary disabled:cursor-not-allowed disabled:opacity-40"
    />
  );
}

// Re-export ColumnDef for consumers
export type { ColumnDef } from '@tanstack/react-table';

export type DataTableColumn<TData> = ColumnDef<TData, unknown> & {
  sortKey?: string;
};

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
  toolbar?: React.ReactNode;
  /** Fetch the page again this often (backing off while it fails). */
  pollEveryMs?: number;
  state?: ControlledServerTableState;
  onPageChange?: (page: number) => void;
  onSearchChange?: (search: string) => void;
  onSortChange?: (
    sortBy: string | undefined,
    sortOrder: 'asc' | 'desc',
  ) => void;
  /** Adds a checkbox to each row and one that picks the whole page. */
  selection?: DataTableSelection<TData>;
  /** Shown above the rows, such as a `BulkActionBar` for the selection. */
  bulkBar?: React.ReactNode;
  /** Each row's accessible name for its checkbox, such as its title. */
  rowLabel?: (row: TData) => string;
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
  const canPrev = page > 1;
  const canNext = page < total_pages;

  return (
    <div className="flex items-center justify-between px-3 py-2 border-t">
      <span className="text-xs text-muted-foreground">
        {t('table.results', { count: total })}
        {isFetching && ` · ${t('table.loading')}`}
      </span>
      <div className="flex items-center gap-1">
        <Button
          aria-label={t('table.firstPage')}
          variant="ghost"
          size="icon"
          className="h-7 w-7"
          onClick={() => setPage(1)}
          disabled={!canPrev}
        >
          <ChevronsLeft className="h-3.5 w-3.5" />
        </Button>
        <Button
          aria-label={t('table.previousPage')}
          variant="ghost"
          size="icon"
          className="h-7 w-7"
          onClick={() => setPage(page - 1)}
          disabled={!canPrev}
        >
          <ChevronLeft className="h-3.5 w-3.5" />
        </Button>
        <span className="text-xs px-2 text-muted-foreground">
          {page} / {total_pages || 1}
        </span>
        <Button
          aria-label={t('table.nextPage')}
          variant="ghost"
          size="icon"
          className="h-7 w-7"
          onClick={() => setPage(page + 1)}
          disabled={!canNext}
        >
          <ChevronRight className="h-3.5 w-3.5" />
        </Button>
        <Button
          aria-label={t('table.lastPage')}
          variant="ghost"
          size="icon"
          className="h-7 w-7"
          onClick={() => setPage(total_pages)}
          disabled={!canNext}
        >
          <ChevronsRight className="h-3.5 w-3.5" />
        </Button>
      </div>
    </div>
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
  pollEveryMs,
  state,
  onPageChange,
  onSearchChange,
  onSortChange,
  selection,
  bulkBar,
  rowLabel,
}: DataTableProps<TData>) {
  const { t } = useTranslation();
  const {
    data,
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
    pollEveryMs,
    state,
    onPageChange,
    onSearchChange,
    onSortChange,
  });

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
          <Checkbox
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
          <Checkbox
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
      {(searchable || toolbar) && (
        <div className="flex flex-wrap items-center gap-2 p-3 border-b">
          {searchable && (
            <div className="relative w-full sm:w-auto sm:flex-1 sm:max-w-sm">
              <Search
                className="pointer-events-none absolute top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground"
                style={{ insetInlineStart: '0.625rem' }}
              />
              <Input
                aria-label={searchPlaceholder ?? t('table.search')}
                placeholder={searchPlaceholder ?? t('table.search')}
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                className="h-8 text-sm"
                style={{ paddingInlineStart: '2rem' }}
              />
            </div>
          )}
          {toolbar}
        </div>
      )}

      {bulkBar && <div className="border-b p-3">{bulkBar}</div>}
      {(view.status === 'data' || view.status === 'empty') &&
        view.refreshError != null && (
          <RefreshFailedNotice retry={view.retry} className="m-3" />
        )}
      {/* Focusable, so a keyboard can scroll a table wider than the screen. */}
      <div className="overflow-x-auto" tabIndex={0}>
        <table className="w-full text-sm">
          <thead>
            {table.getHeaderGroups().map((headerGroup) => (
              <tr key={headerGroup.id} className="border-b bg-muted/40">
                {headerGroup.headers.map((header) => {
                  const colDef = header.column
                    .columnDef as DataTableColumn<TData>;
                  const isSortable = !!colDef.sortKey;

                  return (
                    <th
                      key={header.id}
                      className={`whitespace-nowrap px-3 py-2 text-left font-medium text-foreground/80 ${
                        isSortable
                          ? 'cursor-pointer select-none hover:text-foreground transition-colors'
                          : ''
                      }`}
                      // A sized column keeps its size on a narrow screen:
                      // the table scrolls sideways instead of squeezing it.
                      style={
                        header.getSize() !== 150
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
                  className="border-b last:border-0 transition-colors hover:bg-muted/30 aria-selected:bg-primary/5"
                >
                  {row.getVisibleCells().map((cell) => (
                    <td
                      key={cell.id}
                      className="px-3 py-2 [&_time]:whitespace-nowrap"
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

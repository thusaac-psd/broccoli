import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Checkbox,
  DataTable,
  type DataTableColumn,
  FilterDropdown,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import {
  ArrowLeftRight,
  CheckCircle2,
  CircleDashed,
  Columns2,
  Filter,
  Gauge,
  ListChecks,
  XCircle,
} from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';

import { keys, useSimilarityApi } from '../api';
import { flagThreshold, personName } from '../lib/format';
import type { PageParams } from '../lib/query';
import { settled } from '../lib/settle';
import { useResultTable } from '../lib/useResultTable';
import type { Overview, Pair, PairFilters, Review } from '../types';
import { BulkActionBar } from './BulkActionBar';
import { CompareDialog } from './CompareDialog';
import { ExportCsv } from './ExportCsv';
import { PairReview } from './ReviewPill';
import { SimilarityBar } from './SimilarityBar';

const PER_PAGE = 25;

/** The ranked pair list with its filters, bulk review and the compare view. */
export function PairsTable({
  contestId,
  overview,
  filters,
  onFiltersChange,
}: {
  contestId: number;
  overview: Overview;
  filters: PairFilters;
  onFiltersChange: (next: PairFilters) => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const queryClient = useQueryClient();
  const table = useResultTable(filters, 'pairs');
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [rows, setRows] = useState<Pair[]>([]);
  const [openPair, setOpenPair] = useState<number | null>(null);
  const [confirm, confirmDialog] = useConfirmDialog();

  const fetchPairs = useCallback(
    async (_api: unknown, page: PageParams) => {
      const result = await api.pairs(filters, page);
      setRows(result.data);
      return result;
    },
    [api, filters],
  );

  const toggle = useCallback((id: number, on: boolean) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  }, []);

  const reviewSelected = useCallback(
    async (status: Review) => {
      const ids = [...selected];
      try {
        const data = await settled(api.review(ids, status), t);
        toast.success(
          t(`dolos.bulk.done.${status}`, {
            count: data?.data.updated ?? ids.length,
          }),
        );
        setSelected(new Set());
      } finally {
        void queryClient.invalidateQueries({ queryKey: keys.all(contestId) });
      }
    },
    [api, contestId, queryClient, selected, t],
  );

  const askReview = (status: Review) =>
    confirm({
      title: t(`dolos.bulk.title.${status}`),
      description: t(`dolos.bulk.confirm.${status}`, { count: selected.size }),
      confirmLabel: t(`dolos.bulk.action.${status}`),
      destructive: status === 'confirmed',
      failureMessage: t('dolos.review.failed'),
      onConfirm: () => reviewSelected(status),
    });

  const columns = useMemo<DataTableColumn<Pair>[]>(
    () => [
      {
        id: 'select',
        header: ({ table }) => {
          const ids = table
            .getRowModel()
            .rows.map((r) => (r.original as Pair).id);
          const all = ids.length > 0 && ids.every((id) => selected.has(id));
          const some = ids.some((id) => selected.has(id));
          return (
            <Checkbox
              aria-label={t('dolos.pairs.selectPage')}
              checked={all ? true : some ? 'indeterminate' : false}
              onCheckedChange={() =>
                setSelected((prev) => {
                  const next = new Set(prev);
                  for (const id of ids) {
                    if (all) next.delete(id);
                    else next.add(id);
                  }
                  return next;
                })
              }
            />
          );
        },
        cell: ({ row }) => (
          <Checkbox
            aria-label={t('dolos.pairs.selectPair', {
              left: personName(
                row.original.left_username,
                row.original.left_display_name,
              ),
              right: personName(
                row.original.right_username,
                row.original.right_display_name,
              ),
            })}
            checked={selected.has(row.original.id)}
            onCheckedChange={(checked) =>
              toggle(row.original.id, checked === true)
            }
          />
        ),
      },
      {
        id: 'contestants',
        header: t('dolos.pairs.col.contestants'),
        cell: ({ row }) => (
          <button
            type="button"
            className="flex items-center gap-1.5 whitespace-nowrap text-left font-medium text-foreground hover:text-primary"
            onClick={() => setOpenPair(row.original.id)}
          >
            <span
              className="max-w-28 truncate 2xl:max-w-52"
              title={personName(
                row.original.left_username,
                row.original.left_display_name,
              )}
            >
              {personName(
                row.original.left_username,
                row.original.left_display_name,
              )}
            </span>
            <ArrowLeftRight className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
            <span
              className="max-w-28 truncate 2xl:max-w-52"
              title={personName(
                row.original.right_username,
                row.original.right_display_name,
              )}
            >
              {personName(
                row.original.right_username,
                row.original.right_display_name,
              )}
            </span>
          </button>
        ),
      },
      {
        id: 'problem',
        header: t('dolos.pairs.col.problem'),
        cell: ({ row }) => (
          <span className="flex items-center gap-2">
            <span className="inline-flex h-6 min-w-6 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold">
              {row.original.label ?? '?'}
            </span>
            <span className="max-w-48 truncate text-xs text-muted-foreground max-xl:hidden">
              {row.original.title}
            </span>
          </span>
        ),
      },
      {
        id: 'similarity',
        sortKey: 'similarity',
        header: t('dolos.pairs.col.similarity'),
        cell: ({ row }) => (
          <SimilarityBar
            similarity={row.original.similarity}
            flagThreshold={flagThreshold(overview, row.original.problem_id)}
          />
        ),
      },
      {
        id: 'longest',
        sortKey: 'longest',
        header: t('dolos.pairs.col.longest'),
        cell: ({ row }) => (
          <span className="tabular-nums text-sm">{row.original.longest}</span>
        ),
      },
      {
        id: 'overlap',
        sortKey: 'overlap',
        header: t('dolos.pairs.col.overlap'),
        cell: ({ row }) => (
          <span className="tabular-nums text-sm">{row.original.overlap}</span>
        ),
      },
      {
        id: 'review',
        header: t('dolos.pairs.col.review'),
        cell: ({ row }) => <PairReview pair={row.original} />,
      },
      {
        id: 'actions',
        header: '',
        cell: ({ row }) => (
          <div className="flex justify-end">
            <Button
              variant="outline"
              size="sm"
              className="h-7 gap-1 text-xs"
              onClick={() => setOpenPair(row.original.id)}
            >
              <Columns2 className="h-3.5 w-3.5" />
              {t('dolos.pairs.compare')}
            </Button>
          </div>
        ),
      },
    ],
    [overview, selected, t, toggle],
  );

  const problemOptions = [
    { value: 'all', label: t('dolos.filter.allProblems') },
    ...overview.problems.map((p) => ({
      value: String(p.problem_id),
      label: `${p.label} · ${p.title}`,
    })),
  ];
  const reviewOptions = [
    { value: 'all', label: t('dolos.filter.anyReview') },
    { value: 'unreviewed', label: t('dolos.review.unreviewed') },
    { value: 'confirmed', label: t('dolos.review.confirmed') },
    { value: 'dismissed', label: t('dolos.review.dismissed') },
  ];
  const similarityOptions = [
    {
      value: 'flagged',
      label: overview.flag_per_problem
        ? t('dolos.filter.flaggedOwn')
        : t('dolos.filter.flagged', { percent: overview.flag_threshold }),
    },
    ...[90, 50]
      .filter((p) => overview.flag_per_problem || p !== overview.flag_threshold)
      .map((p) => ({
        value: String(p),
        label: t('dolos.filter.atLeast', { percent: p }),
      })),
    {
      value: 'all',
      label: t('dolos.filter.allKept', { percent: overview.min_similarity }),
    },
  ];

  const setFilter = (next: PairFilters) => {
    setSelected(new Set());
    onFiltersChange(next);
  };

  // Away from what Reset restores: flagged and unreviewed, for everyone.
  const active =
    filters.problemId != null ||
    filters.review !== 'unreviewed' ||
    !filters.flagged ||
    filters.userId != null ||
    filters.withUserId != null;

  const toolbar = (
    // On a phone the filters wrap onto their own rows, so search keeps its
    // width.
    <div className="flex flex-wrap items-center gap-2 max-sm:w-full">
      <FilterDropdown
        icon={<ListChecks className="h-4 w-4" />}
        value={filters.problemId == null ? 'all' : String(filters.problemId)}
        options={problemOptions}
        onChange={(v) =>
          setFilter({
            ...filters,
            problemId: v === 'all' ? undefined : Number(v),
          })
        }
        className="w-auto max-w-72"
      />
      <FilterDropdown
        icon={<Filter className="h-4 w-4" />}
        value={filters.review ?? 'all'}
        options={reviewOptions}
        onChange={(v) =>
          setFilter({
            ...filters,
            review: v === 'all' ? undefined : (v as Review),
          })
        }
        className="w-auto"
      />
      <FilterDropdown
        icon={<Gauge className="h-4 w-4" />}
        value={
          filters.flagged
            ? 'flagged'
            : filters.minSimilarity == null
              ? 'all'
              : String(filters.minSimilarity)
        }
        options={similarityOptions}
        onChange={(v) =>
          setFilter({
            ...filters,
            flagged: v === 'flagged',
            minSimilarity:
              v === 'all' || v === 'flagged' ? undefined : Number(v),
          })
        }
        className="w-auto"
      />
      <ExportCsv
        contestId={contestId}
        kind="pairs"
        query={table.query}
        selected={selected}
      />
      {active && (
        <Button
          variant="ghost"
          size="sm"
          className="h-9 text-xs"
          onClick={() => setFilter({ flagged: true, review: 'unreviewed' })}
        >
          {t('dolos.filter.reset')}
        </Button>
      )}
    </div>
  );

  const openIndex = rows.findIndex((r) => r.id === openPair);

  return (
    <div className="space-y-3">
      <BulkActionBar
        selectedCount={selected.size}
        onClear={() => setSelected(new Set())}
      >
        <Button
          variant="destructive"
          size="sm"
          className="h-7 gap-1 text-xs"
          onClick={() => askReview('confirmed')}
        >
          <XCircle className="h-3.5 w-3.5" />
          {t('dolos.bulk.action.confirmed')}
        </Button>
        <Button
          variant="outline"
          size="sm"
          className="h-7 gap-1 text-xs"
          onClick={() => askReview('dismissed')}
        >
          <CheckCircle2 className="h-3.5 w-3.5" />
          {t('dolos.bulk.action.dismissed')}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          className="h-7 gap-1 text-xs"
          onClick={() => askReview('unreviewed')}
        >
          <CircleDashed className="h-3.5 w-3.5" />
          {t('dolos.bulk.action.unreviewed')}
        </Button>
      </BulkActionBar>

      <DataTable<Pair>
        {...table.controls}
        columns={columns}
        queryKey={keys.pairs(contestId, filters)}
        fetchFn={fetchPairs}
        searchable
        searchPlaceholder={t('dolos.pairs.search')}
        defaultPerPage={PER_PAGE}
        emptyMessage={t('dolos.pairs.empty')}
        toolbar={toolbar}
      />

      <CompareDialog
        contestId={contestId}
        pairId={openPair}
        flagThreshold={flagThreshold(
          overview,
          rows.find((r) => r.id === openPair)?.problem_id,
        )}
        onClose={() => setOpenPair(null)}
        onPrev={
          openIndex > 0 ? () => setOpenPair(rows[openIndex - 1].id) : undefined
        }
        onNext={
          openIndex >= 0 && openIndex < rows.length - 1
            ? () => setOpenPair(rows[openIndex + 1].id)
            : undefined
        }
      />
      {confirmDialog}
    </div>
  );
}

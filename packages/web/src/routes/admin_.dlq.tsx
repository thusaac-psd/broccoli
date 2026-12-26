import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { DLQ_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  BulkActionBar,
  Button,
  Skeleton,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { AlertCircle, CheckCheck, Loader2, RotateCcw } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useSearchParams } from 'react-router';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { DlqFilterBar } from '@/features/dlq/components/DlqFilterBar';
import { DlqMessageDetailDialog } from '@/features/dlq/components/DlqMessageDetailDialog';
import { DlqMessageList } from '@/features/dlq/components/DlqMessageList';
import { DlqStatsSummary } from '@/features/dlq/components/DlqStatsSummary';
import {
  dlqApiFilter,
  type DlqFilterState,
  picksAllMatching,
  readDlqFilter,
  writeDlqFilter,
} from '@/features/dlq/filter';
import { type DlqSelection, useDlqBulk } from '@/features/dlq/hooks/useDlqBulk';
import { useDlqList } from '@/features/dlq/hooks/useDlqList';
import { useDlqStats } from '@/features/dlq/hooks/useDlqStats';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

const PER_PAGE = 25;

const ROW_SKELETONS = ['s1', 's2', 's3', 's4', 's5'];

export const handle: RouteHandle = pageTitle('dlq.title');

export default function AdminDlqPage() {
  const { t } = useTranslation();
  const { user } = useAuth();

  const [searchParams, setSearchParams] = useSearchParams();
  const filterState = readDlqFilter(searchParams);
  const page = Math.max(1, Number(searchParams.get('page')) || 1);
  const filter = dlqApiFilter(filterState);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [picked, setPicked] = useState<ReadonlySet<number>>(() => new Set());
  const [allMatching, setAllMatching] = useState(false);
  const bulk = useDlqBulk();
  const [confirm, confirmDialog] = useConfirmDialog();

  const clearPicked = () => {
    setPicked(new Set());
    setAllMatching(false);
  };
  const setFilter = (next: DlqFilterState) => {
    const params = writeDlqFilter(searchParams, next);
    params.delete('page');
    setSearchParams(params, { replace: true });
    clearPicked();
  };
  const setPage = (next: number, replace = false) => {
    const params = new URLSearchParams(searchParams);
    if (next <= 1) params.delete('page');
    else params.set('page', String(next));
    setSearchParams(params, { replace });
  };

  // Gate the polling queries on the same permission as the render guard below.
  // React runs these hooks before the early Unauthorized return, so without
  // the gate an unauthorized viewer would 403-loop /dlq and /dlq/stats.
  const canManageDlq = !!user?.permissions.includes(DLQ_MANAGE);
  const stats = useDlqStats({ enabled: canManageDlq });
  const list = useDlqList({
    page,
    perPage: PER_PAGE,
    filter,
    enabled: canManageDlq,
  });
  // Resolving or retrying every message on the last page moves back to the
  // new last page, instead of reading as an empty queue.
  const totalPages = list.isPlaceholderData
    ? undefined
    : list.data?.pagination.total_pages;
  const lastPage =
    totalPages === undefined ? undefined : Math.max(1, totalPages);
  useEffect(() => {
    if (lastPage !== undefined && page > lastPage) setPage(lastPage, true);
  });
  const pageIds = list.data?.data.map((m) => m.id) ?? [];
  const pageFullyPicked =
    pageIds.length > 0 && pageIds.every((id) => picked.has(id));
  const matchingCount = list.data?.pagination.total ?? 0;
  const selection: DlqSelection = allMatching
    ? { kind: 'filter', filter }
    : { kind: 'ids', ids: [...picked] };
  const togglePicked = (id: number) => {
    setAllMatching(false);
    setPicked((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };
  const togglePage = () => {
    setAllMatching(false);
    setPicked((prev) => {
      const next = new Set(prev);
      if (pageIds.every((id) => next.has(id))) {
        for (const id of pageIds) next.delete(id);
      } else {
        for (const id of pageIds) next.add(id);
      }
      return next;
    });
  };
  const act = (action: 'retry' | 'resolve') => {
    const count = allMatching ? matchingCount : picked.size;
    confirm({
      title:
        action === 'retry'
          ? t('dlq.bulk.retryConfirmTitle', { count })
          : t('dlq.bulk.resolveConfirmTitle', { count }),
      description:
        action === 'retry'
          ? t('dlq.bulk.retryConfirm')
          : t('dlq.bulk.resolveConfirm'),
      confirmLabel:
        action === 'retry' ? t('dlq.bulk.retry') : t('dlq.bulk.resolve'),
      // Resolving deletes the messages.
      destructive: action === 'resolve',
      onConfirm: async () => {
        const done = await (action === 'retry'
          ? bulk.retry(selection)
          : bulk.resolve(selection));
        if (done) clearPicked();
      },
    });
  };

  if (!canManageDlq) {
    return <Unauthorized />;
  }

  return (
    <PageLayout pageId="admin-dlq" title={t('dlq.title')}>
      {stats.error && (
        <p className="flex items-center gap-2 text-sm text-destructive">
          <AlertCircle className="size-4 shrink-0" aria-hidden />
          {t('dlq.error.stats')}
        </p>
      )}

      {stats.isLoading && !stats.data && <Skeleton className="h-14 w-full" />}

      {stats.data && <DlqStatsSummary stats={stats.data} />}

      <section className="space-y-3">
        <h2 className="text-sm font-semibold">{t('dlq.list.title')}</h2>
        <DlqFilterBar
          value={filterState}
          errorCodes={Object.keys(
            stats.data?.unresolved_by_error_code ?? {},
          ).sort()}
          onChange={setFilter}
        />
        {list.error && (
          <div className="flex items-start gap-3 rounded-md border border-destructive/40 bg-destructive/5 p-3 text-sm">
            <AlertCircle className="h-4 w-4 shrink-0 text-destructive" />
            <p>{t('dlq.error.list')}</p>
          </div>
        )}

        {list.isLoading && !list.data && (
          <div className="space-y-2">
            {ROW_SKELETONS.map((k) => (
              <Skeleton key={k} className="h-12 w-full" />
            ))}
          </div>
        )}

        <BulkActionBar
          selectedCount={picked.size}
          allMatching={allMatching}
          matchingCount={matchingCount}
          onSelectAllMatching={
            pageFullyPicked && picksAllMatching(filter)
              ? () => setAllMatching(true)
              : undefined
          }
          onClear={clearPicked}
        >
          <Button
            variant="outline"
            size="sm"
            disabled={bulk.pending}
            onClick={() => act('resolve')}
          >
            <CheckCheck className="h-4 w-4" />
            {t('dlq.bulk.resolve')}
          </Button>
          <Button
            size="sm"
            disabled={bulk.pending}
            onClick={() => act('retry')}
          >
            {bulk.pending ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <RotateCcw className="h-4 w-4" />
            )}
            {t('dlq.bulk.retry')}
          </Button>
        </BulkActionBar>

        {list.data && (
          <DlqMessageList
            data={list.data}
            filtered={Object.keys(filter).some((key) => key !== 'resolved')}
            onSelect={setSelectedId}
            onPageChange={setPage}
            picked={picked}
            onTogglePicked={togglePicked}
            onTogglePage={togglePage}
          />
        )}
      </section>

      {confirmDialog}

      <DlqMessageDetailDialog
        messageId={selectedId}
        onOpenChange={(open) => {
          if (!open) setSelectedId(null);
        }}
      />
    </PageLayout>
  );
}

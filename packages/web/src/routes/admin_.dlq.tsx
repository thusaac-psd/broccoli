import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { DLQ_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  Skeleton,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { AlertCircle, Inbox } from 'lucide-react';
import { useState } from 'react';
import { useSearchParams } from 'react-router';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { DlqBulkBar } from '@/features/dlq/components/DlqBulkBar';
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

const STAT_SKELETONS = ['unresolved', 'resolved', 'op', 'stuck'];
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
  const setPage = (next: number) => {
    const params = new URLSearchParams(searchParams);
    if (next <= 1) params.delete('page');
    else params.set('page', String(next));
    setSearchParams(params);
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
    <PageLayout
      pageId="admin-dlq"
      title={t('dlq.title')}
      subtitle={t('dlq.subtitle')}
      icon={<Inbox className="h-6 w-6 text-primary" />}
    >
      {stats.error && (
        <Card className="border-destructive">
          <CardContent className="pt-6 flex items-start gap-3">
            <AlertCircle className="h-5 w-5 text-destructive shrink-0" />
            <p className="text-sm text-destructive">{t('dlq.error.stats')}</p>
          </CardContent>
        </Card>
      )}

      {stats.isLoading && !stats.data && (
        <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
          {STAT_SKELETONS.map((k) => (
            <Skeleton key={k} className="h-24 w-full" />
          ))}
        </div>
      )}

      {stats.data && <DlqStatsSummary stats={stats.data} />}

      <Card className="mt-6">
        <CardHeader className="space-y-3">
          <CardTitle className="text-base">{t('dlq.list.title')}</CardTitle>
          <DlqFilterBar
            value={filterState}
            errorCodes={Object.keys(
              stats.data?.unresolved_by_error_code ?? {},
            ).sort()}
            onChange={setFilter}
          />
        </CardHeader>
        <CardContent>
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

          <DlqBulkBar
            pickedCount={picked.size}
            allMatching={allMatching}
            matchingCount={matchingCount}
            pageFullyPicked={pageFullyPicked}
            canPickAllMatching={picksAllMatching(filter)}
            pending={bulk.pending}
            onPickAllMatching={() => setAllMatching(true)}
            onClear={clearPicked}
            onRetry={() => act('retry')}
            onResolve={() => act('resolve')}
          />

          {list.data && (
            <DlqMessageList
              data={list.data}
              onSelect={setSelectedId}
              onPageChange={setPage}
              picked={picked}
              onTogglePicked={togglePicked}
              onTogglePage={togglePage}
            />
          )}
        </CardContent>
      </Card>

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

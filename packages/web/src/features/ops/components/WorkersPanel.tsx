import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import {
  loadedData,
  pollInterval,
  useQueryState,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SYSTEM_ADMIN } from '@broccoli/web-sdk/permissions';
import {
  EmptyState,
  Input,
  PaginatedList,
  QueryView,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { AlertCircle, Search } from 'lucide-react';
import { useState } from 'react';

import { systemOverviewKey } from '@/features/system/hooks/useSystemOverview';
import type {
  FleetEntry,
  FleetState,
  SystemOverviewResponse,
} from '@/features/system/types';

import { STATE_DOT, STATE_LABEL } from '../fleet-state';
import { PAGE_SIZE, usePageInRange } from '../paging';
import { useDebounced } from '../use-debounced';
import { WorkersTable } from './WorkersTable';

const fleetKey = ['ops', 'fleet'] as const;

/** The states in the order the counts line reads them. */
const STATES: readonly FleetState[] = [
  'offline',
  'refusing',
  'stale',
  'busy',
  'idle',
];

/** The judging fleet as one server-paged table, the machines that need
 * walking to first. */
export function WorkersPanel({ data }: { data: SystemOverviewResponse }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  const canForget = !!user?.permissions.includes(SYSTEM_ADMIN);
  const [search, setSearch] = useState('');
  const [page, setPage] = useState(1);
  const q = useDebounced(search.trim());

  const query = useQuery({
    queryKey: [...fleetKey, { q, page }],
    refetchInterval: pollInterval(5_000),
    placeholderData: (previous) => previous,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/system/fleet', {
        params: { query: { q: q || undefined, page, per_page: PAGE_SIZE } },
      });
      if (error) throw error;
      return data;
    },
  });
  const loaded = loadedData(useQueryState(query));
  usePageInRange(page, loaded?.pagination.total_pages, setPage);
  const counts = loaded?.counts;

  const forget = (entry: FleetEntry) =>
    confirm({
      title: t('ops.workers.forgetTitle', {
        worker: entry.hostname ?? entry.id,
      }),
      description: t('ops.workers.forgetDescription'),
      confirmLabel: t('ops.workers.forget'),
      failureMessage: t('ops.workers.forgetFailed'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE(
          '/admin/system/workers/{id}/sighting',
          { params: { path: { id: entry.id } } },
        );
        if (error) throw error;
        await Promise.all([
          queryClient.invalidateQueries({ queryKey: fleetKey }),
          queryClient.invalidateQueries({ queryKey: systemOverviewKey }),
        ]);
      },
    });

  return (
    <div className="space-y-3">
      {confirmDialog}
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="relative min-w-48 flex-1 sm:max-w-xs">
          <Search
            className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground"
            aria-hidden
          />
          <Input
            type="search"
            value={search}
            onChange={(e) => {
              setSearch(e.target.value);
              setPage(1);
            }}
            placeholder={t('ops.workers.search')}
            aria-label={t('ops.workers.search')}
            className="pl-8"
          />
        </div>
        {counts && (
          <ul className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
            {STATES.filter((s) => counts[s] > 0).map((s) => (
              <li key={s} className="inline-flex items-center gap-1.5">
                <span
                  className={`h-2 w-2 rounded-full ${STATE_DOT[s]}`}
                  aria-hidden
                />
                {t(STATE_LABEL[s])}
                <span className="font-medium tabular-nums text-foreground">
                  {counts[s]}
                </span>
              </li>
            ))}
          </ul>
        )}
      </div>

      {data.workers_stale && (
        <p className="text-xs text-amber-700 dark:text-amber-400">
          {t('system.workers.stale')}
        </p>
      )}

      {data.incompatible_workers.length > 0 && (
        <div
          role="alert"
          className="rounded-md border border-destructive/40 bg-destructive/5 p-3 text-sm"
        >
          <p className="flex items-center gap-2 font-medium text-destructive">
            <AlertCircle className="h-4 w-4" aria-hidden />
            {t('system.workers.incompatible.title')}
          </p>
          <ul className="mt-2 max-h-32 space-y-1 overflow-y-auto">
            {data.incompatible_workers.map((worker) => (
              <li key={worker.id} className="font-mono text-xs">
                {worker.id}:{' '}
                {worker.version
                  ? t('system.workers.incompatible.version', {
                      version: worker.version,
                    })
                  : t('system.workers.incompatible.unknownVersion')}
              </li>
            ))}
          </ul>
        </div>
      )}

      <QueryView
        query={query}
        isEmpty={(fleet) => fleet.pagination.total === 0}
        empty={
          <EmptyState>
            {q ? t('ops.workers.noMatch') : t('system.workers.empty.title')}
          </EmptyState>
        }
      >
        {(fleet) => (
          <PaginatedList
            items={fleet.entries}
            pagination={fleet.pagination}
            onPageChange={setPage}
            loading={query.isFetching}
          >
            {(entries) => (
              <WorkersTable
                entries={entries}
                onForget={canForget ? forget : undefined}
              />
            )}
          </PaginatedList>
        )}
      </QueryView>
    </div>
  );
}

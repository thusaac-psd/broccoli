import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { SYSTEM_ADMIN } from '@broccoli/web-sdk/permissions';
import { Button, useConfirmDialog } from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { AlertCircle, PowerOff } from 'lucide-react';

import { WorkersGrid } from '@/features/system/components/WorkersGrid';
import { systemOverviewKey } from '@/features/system/hooks/useSystemOverview';
import type {
  OfflineWorker,
  SystemOverviewResponse,
} from '@/features/system/types';

/** The judging fleet: the machines gone silent first (that is what an admin
 * walks to), then what does not run this release, then the live ones. */
export function WorkersPanel({ data }: { data: SystemOverviewResponse }) {
  const { t } = useTranslation();
  return (
    <div className="space-y-6">
      {data.offline_workers.length > 0 && (
        <OfflineWorkers workers={data.offline_workers} />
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
          <p className="mt-1 text-muted-foreground">
            {t('system.workers.incompatible.hint')}
          </p>
          <ul className="mt-2 space-y-1">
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

      <section>
        <h3 className="text-sm font-semibold">
          {t('ops.workers.live.title')}
          <span className="ml-2 font-normal text-muted-foreground tabular-nums">
            {data.workers.length}
          </span>
        </h3>
        <p className="mb-3 text-xs text-muted-foreground">
          {data.workers_stale
            ? t('system.workers.stale')
            : t('system.workers.description')}
        </p>
        <WorkersGrid workers={data.workers} stale={data.workers_stale} />
      </section>
    </div>
  );
}

function OfflineWorkers({ workers }: { workers: readonly OfflineWorker[] }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  const canForget = !!user?.permissions.includes(SYSTEM_ADMIN);

  const forget = (worker: OfflineWorker) =>
    confirm({
      title: t('ops.workers.offline.forgetTitle', {
        worker: worker.hostname ?? worker.id,
      }),
      description: t('ops.workers.offline.forgetDescription'),
      confirmLabel: t('ops.workers.offline.forget'),
      failureMessage: t('ops.workers.offline.forgetFailed'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE(
          '/admin/system/workers/{id}/sighting',
          { params: { path: { id: worker.id } } },
        );
        if (error) throw error;
        await queryClient.invalidateQueries({ queryKey: systemOverviewKey });
      },
    });

  return (
    <section>
      {confirmDialog}
      <h3 className="text-sm font-semibold text-destructive">
        {t('ops.workers.offline.title')}
        <span className="ml-2 font-normal tabular-nums">{workers.length}</span>
      </h3>
      <p className="mb-3 text-xs text-muted-foreground">
        {t('ops.workers.offline.description')}
      </p>
      <ul className="divide-y rounded-lg border border-destructive/40 bg-card">
        {workers.map((w) => (
          <li
            key={w.id}
            className="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 py-2.5"
          >
            <PowerOff
              className="h-4 w-4 shrink-0 text-destructive"
              aria-hidden
            />
            <div className="min-w-0 flex-1">
              <p className="font-medium break-words">{w.hostname ?? w.id}</p>
              <p className="text-xs text-muted-foreground break-words">
                {[w.hostname ? w.id : null, ...w.ip_addresses]
                  .filter(Boolean)
                  .join(' · ')}
              </p>
            </div>
            <span className="text-xs text-muted-foreground">
              {t('ops.workers.offline.lastSeen', {
                time: format.relative(w.last_seen),
              })}
            </span>
            {canForget && (
              <Button variant="ghost" size="sm" onClick={() => forget(w)}>
                {t('ops.workers.offline.forget')}
              </Button>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

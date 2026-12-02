import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SYSTEM_VIEW } from '@broccoli/web-sdk/permissions';
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  ShowMoreList,
  Skeleton,
} from '@broccoli/web-sdk/ui';
import { AlertCircle, Inbox, Network, Server } from 'lucide-react';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { QueueDepthList } from '@/features/system/components/QueueDepthList';
import { ServerReadinessList } from '@/features/system/components/ServerReadinessList';
import { SystemHealthSummary } from '@/features/system/components/SystemHealthSummary';
import { WorkersGrid } from '@/features/system/components/WorkersGrid';
import { useSystemOverview } from '@/features/system/hooks/useSystemOverview';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

const STAT_SKELETONS = [
  'workers',
  'inflight',
  'submissions',
  'queued',
  'parked',
  'dlq',
];

export const handle: RouteHandle = pageTitle('system.title');

export default function AdminSystemPage() {
  const { t } = useTranslation();
  const { user } = useAuth();
  // Gate the poll on the same permission as the render guard below: hooks run
  // before the early Unauthorized return, so without this an unauthorized
  // viewer would 403-loop /admin/system/overview.
  const canViewSystem = !!user?.permissions.includes(SYSTEM_VIEW);
  const { data, isLoading, error } = useSystemOverview({
    enabled: canViewSystem,
  });

  if (!canViewSystem) {
    return <Unauthorized />;
  }

  const totalInFlight = data?.workers.reduce((s, w) => s + w.in_flight, 0) ?? 0;
  // A worker that lacks a platform tool is live but no capacity.
  const acceptingWorkers =
    data?.workers.filter((w) => w.accepting_work).length ?? 0;

  return (
    <PageLayout
      pageId="admin-system"
      title={t('system.title')}
      subtitle={t('system.subtitle')}
      icon={<Server className="h-6 w-6 text-primary" />}
    >
      {error && (
        <Card className="border-destructive">
          <CardContent className="pt-6 flex items-start gap-3">
            <AlertCircle className="h-5 w-5 text-destructive shrink-0" />
            <div>
              <p className="text-destructive font-medium">
                {t('system.error.title')}
              </p>
              <p className="text-sm text-muted-foreground mt-1">
                {t('system.error.hint')}
              </p>
            </div>
          </CardContent>
        </Card>
      )}

      {isLoading && !data && (
        <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
          {STAT_SKELETONS.map((k) => (
            <Skeleton key={k} className="h-24 w-full" />
          ))}
        </div>
      )}

      {data?.queue_state === 'unreachable' && (
        <Card className="mb-6 border-destructive">
          <CardContent className="pt-6 flex items-start gap-3">
            <AlertCircle className="h-5 w-5 text-destructive shrink-0" />
            <div>
              <p className="text-destructive font-medium">
                {t('system.queueUnreachable.title')}
              </p>
              <p className="text-sm text-muted-foreground mt-1">
                {t('system.queueUnreachable.hint')}
              </p>
            </div>
          </CardContent>
        </Card>
      )}

      {data?.queue_state === 'reachable' &&
        data.intake === 'none_accepting' && (
          <Card className="mb-6 border-destructive">
            <CardContent className="pt-6 flex items-start gap-3">
              <AlertCircle className="h-5 w-5 text-destructive shrink-0" />
              <div>
                <p className="text-destructive font-medium">
                  {t('system.noneAccepting.title')}
                </p>
                <p className="text-sm text-muted-foreground mt-1">
                  {t('system.noneAccepting.hint')}
                </p>
              </div>
            </CardContent>
          </Card>
        )}

      {data && (
        <>
          <SystemHealthSummary
            workersAccepting={acceptingWorkers}
            totalInFlight={totalInFlight}
            submissionsInProgress={data.submissions_in_progress}
            submissionsQueued={data.submissions_queued}
            submissionsParked={data.submissions_parked}
            dlqUnresolved={data.dlq_unresolved_count}
          />

          <div className="mt-6 grid gap-6 lg:grid-cols-3">
            <Card className="lg:col-span-2">
              <CardHeader>
                <CardTitle className="flex items-center gap-2 text-base">
                  <Server className="h-4 w-4" />
                  {t('system.workers.title')}
                </CardTitle>
                <CardDescription>
                  {data.workers_stale
                    ? t('system.workers.stale')
                    : t('system.workers.description')}
                </CardDescription>
              </CardHeader>
              <CardContent>
                {data.incompatible_workers.length > 0 && (
                  <div
                    role="alert"
                    className="mb-4 rounded-md border border-destructive/40 bg-destructive/5 p-3 text-sm"
                  >
                    <p className="flex items-center gap-2 font-medium text-destructive">
                      <AlertCircle className="h-4 w-4" />
                      {t('system.workers.incompatible.title')}
                    </p>
                    <p className="mt-1 text-muted-foreground">
                      {t('system.workers.incompatible.hint')}
                    </p>
                    <ShowMoreList items={data.incompatible_workers}>
                      {(shown) => (
                        <ul className="mt-2 space-y-1">
                          {shown.map((worker) => (
                            <li key={worker.id} className="font-mono text-xs">
                              {worker.id}:{' '}
                              {worker.version
                                ? t('system.workers.incompatible.version', {
                                    version: worker.version,
                                  })
                                : t(
                                    'system.workers.incompatible.unknownVersion',
                                  )}
                            </li>
                          ))}
                        </ul>
                      )}
                    </ShowMoreList>
                  </div>
                )}
                <WorkersGrid
                  workers={data.workers}
                  stale={data.workers_stale}
                />
              </CardContent>
            </Card>

            <Card>
              <CardHeader>
                <CardTitle className="flex items-center gap-2 text-base">
                  <Inbox className="h-4 w-4" />
                  {t('system.queues.title')}
                </CardTitle>
                <CardDescription>
                  {t('system.queues.description')}
                </CardDescription>
              </CardHeader>
              <CardContent>
                <QueueDepthList queues={data.queues} />
              </CardContent>
            </Card>

            <Card className="lg:col-span-3">
              <CardHeader>
                <CardTitle className="flex items-center gap-2 text-base">
                  <Network className="h-4 w-4" />
                  {t('system.servers.title')}
                </CardTitle>
                <CardDescription>
                  {t('system.servers.description')}
                </CardDescription>
              </CardHeader>
              <CardContent>
                <ServerReadinessList
                  servers={data.servers}
                  mixed={data.servers_mixed}
                />
              </CardContent>
            </Card>
          </div>
        </>
      )}
    </PageLayout>
  );
}

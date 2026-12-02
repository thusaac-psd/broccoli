import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SYSTEM_VIEW } from '@broccoli/web-sdk/permissions';
import {
  Card,
  CardContent,
  ShowMoreList,
  Skeleton,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from '@broccoli/web-sdk/ui';
import { AlertCircle, Server } from 'lucide-react';
import { useSearchParams } from 'react-router';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { QueuesTable } from '@/features/system/components/QueuesTable';
import { ServerReadinessList } from '@/features/system/components/ServerReadinessList';
import { SystemHealthSummary } from '@/features/system/components/SystemHealthSummary';
import { WorkersTable } from '@/features/system/components/WorkersTable';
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

const VIEWS = ['workers', 'queues', 'servers'] as const;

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
  const [searchParams, setSearchParams] = useSearchParams();
  const view = VIEWS.find((v) => v === searchParams.get('view')) ?? 'workers';
  const setView = (next: string) =>
    setSearchParams(
      (previous) => {
        const params = new URLSearchParams(previous);
        params.set('view', next);
        return params;
      },
      { replace: true },
    );

  if (!canViewSystem) {
    return <Unauthorized />;
  }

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
            workersAccepting={data.workers_accepting}
            totalInFlight={data.in_flight}
            submissionsInProgress={data.submissions_in_progress}
            submissionsQueued={data.submissions_queued}
            submissionsParked={data.submissions_parked}
            dlqUnresolved={data.dlq_unresolved_count}
          />

          {data.incompatible_workers.length > 0 && (
            <div
              role="alert"
              className="mt-6 rounded-md border border-destructive/40 bg-destructive/5 p-3 text-sm"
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
                          : t('system.workers.incompatible.unknownVersion')}
                      </li>
                    ))}
                  </ul>
                )}
              </ShowMoreList>
            </div>
          )}

          <Tabs value={view} onValueChange={setView} className="mt-6">
            <TabsList>
              <TabsTrigger value="workers">
                {t('system.workers.title')}
                <span className="ml-1.5 tabular-nums text-muted-foreground">
                  {data.workers_live}
                </span>
              </TabsTrigger>
              <TabsTrigger value="queues">
                {t('system.queues.title')}
              </TabsTrigger>
              <TabsTrigger value="servers">
                {t('system.servers.title')}
                <span className="ml-1.5 tabular-nums text-muted-foreground">
                  {data.servers.length}
                </span>
              </TabsTrigger>
            </TabsList>
            <TabsContent value="workers" className="mt-4 space-y-2">
              {data.workers_stale && (
                <p className="text-sm text-amber-600">
                  {t('system.workers.stale')}
                </p>
              )}
              <WorkersTable stale={data.workers_stale} />
            </TabsContent>
            <TabsContent value="queues" className="mt-4">
              <QueuesTable />
            </TabsContent>
            <TabsContent value="servers" className="mt-4">
              <ServerReadinessList
                servers={data.servers}
                mixed={data.servers_mixed}
              />
            </TabsContent>
          </Tabs>
        </>
      )}
    </PageLayout>
  );
}

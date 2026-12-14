import { useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  CONTEST_MANAGE,
  DLQ_MANAGE,
  SUBMISSION_REJUDGE,
  SYSTEM_ADMIN,
  SYSTEM_VIEW,
} from '@broccoli/web-sdk/permissions';
import {
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  QueryErrorState,
  Skeleton,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from '@broccoli/web-sdk/ui';
import { AlertCircle, Inbox, Network, PauseCircle } from 'lucide-react';
import { useState } from 'react';
import { Link, useSearchParams } from 'react-router';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import type { OpsTab } from '@/features/ops/alerts';
import { AlertChannelsButton } from '@/features/ops/components/AlertChannelsDialog';
import { BroadcastPanel } from '@/features/ops/components/BroadcastPanel';
import { ContestantIssuesPanel } from '@/features/ops/components/ContestantIssuesPanel';
import { HoldBanners } from '@/features/ops/components/HoldBanner';
import { HoldDialog } from '@/features/ops/components/HoldDialog';
import { LogsPanel } from '@/features/ops/components/LogsPanel';
import { NotifyMenu } from '@/features/ops/components/NotifyMenu';
import { OpsStatus } from '@/features/ops/components/OpsStatus';
import { PulseTiles } from '@/features/ops/components/PulseTiles';
import { QueuePanel } from '@/features/ops/components/QueuePanel';
import { SystemErrorsPanel } from '@/features/ops/components/SystemErrorsPanel';
import { TrendCharts } from '@/features/ops/components/TrendCharts';
import { WorkersPanel } from '@/features/ops/components/WorkersPanel';
import { logsHref, TAB_PARAMS } from '@/features/ops/ops-links';
import { LiveUpdatesSwitch } from '@/features/system/components/LiveUpdatesSwitch';
import { QueuesTable } from '@/features/system/components/QueuesTable';
import { ServerReadinessList } from '@/features/system/components/ServerReadinessList';
import { useSystemOverview } from '@/features/system/hooks/useSystemOverview';
import type { SystemOverviewResponse } from '@/features/system/types';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('ops.title');

type PageTab = 'overview' | OpsTab;
const TABS: readonly PageTab[] = [
  'overview',
  'queue',
  'issues',
  'errors',
  'workers',
  'logs',
  'infra',
  'broadcast',
];
const TAB_LABEL = {
  overview: 'ops.tab.overview',
  queue: 'ops.tab.queue',
  issues: 'ops.tab.issues',
  errors: 'ops.tab.errors',
  workers: 'ops.tab.workers',
  logs: 'ops.tab.logs',
  infra: 'ops.tab.infra',
  broadcast: 'ops.tab.broadcast',
} as const;

const PULSE_SKELETONS = ['a', 'b', 'c', 'd', 'e', 'f'];

/**
 * The view an admin keeps open on contest day: whether anything needs
 * them, what contestants feel (verdict wait, failures), the last hour, and
 * the place to drill into who ran into what. Holding judging starts here.
 */
export default function OperationsPage() {
  const { t } = useTranslation();
  const { user } = useAuth();
  // Gate the poll on the same permission as the render guard below: hooks
  // run before the early return, so an unauthorized viewer would otherwise
  // poll into 403s.
  const canView = !!user?.permissions.includes(SYSTEM_VIEW);
  const canHold = !!user?.permissions.includes(SUBMISSION_REJUDGE);
  const canManageChannels = !!user?.permissions.includes(SYSTEM_ADMIN);
  const query = useSystemOverview({ enabled: canView });
  const state = useQueryState(query);
  const [holding, setHolding] = useState(false);
  const [params, setParams] = useSearchParams();
  const requested = params.get('tab');
  const canSeeBroadcast = !!user?.permissions.includes(CONTEST_MANAGE);
  const tab: PageTab =
    TABS.includes(requested as PageTab) &&
    (requested !== 'broadcast' || canSeeBroadcast)
      ? (requested as PageTab)
      : 'overview';

  if (!canView) return <Unauthorized />;

  const openTab = (next: PageTab) => {
    const nextParams = new URLSearchParams(params);
    if (next === 'overview') nextParams.delete('tab');
    else nextParams.set('tab', next);
    for (const [owner, keys] of Object.entries(TAB_PARAMS)) {
      if (owner !== next) for (const key of keys) nextParams.delete(key);
    }
    setParams(nextParams, { replace: true, preventScrollReset: true });
  };
  const data =
    state.status === 'data' || state.status === 'empty'
      ? state.data
      : undefined;

  return (
    <PageLayout
      pageId="admin-system"
      title={t('ops.title')}
      actions={
        <div className="flex flex-wrap items-center gap-2 sm:justify-end">
          <NotifyMenu />
          {canManageChannels && <AlertChannelsButton />}
          {canHold && (
            <Button
              variant="outline"
              size="sm"
              disabled={!data}
              onClick={() => setHolding(true)}
              className="border-amber-500/60 text-amber-800 hover:bg-amber-50 dark:text-amber-300 dark:hover:bg-amber-950/40"
            >
              <PauseCircle className="mr-1.5 h-4 w-4" aria-hidden />
              {t('ops.hold.button')}
            </Button>
          )}
        </div>
      }
    >
      {state.status === 'loading' && (
        <div className="space-y-4">
          <Skeleton className="h-14 w-full" />
          <div className="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-6">
            {PULSE_SKELETONS.map((k) => (
              <Skeleton key={k} className="h-24 w-full" />
            ))}
          </div>
          <Skeleton className="h-48 w-full" />
        </div>
      )}
      {state.status === 'error' && <QueryErrorState state={state} />}

      {data && (
        <div className="space-y-6">
          {state.status !== 'loading' &&
            state.status !== 'error' &&
            state.status !== 'idle' &&
            state.refreshError != null && (
              <RefreshFailed at={query.dataUpdatedAt} retry={state.retry} />
            )}
          <HoldBanners holds={data.holds} showOpsLink={false} />
          <OpsStatus alerts={data.alerts} onOpenTab={openTab} />
          <OpsTabs data={data} tab={tab} onOpenTab={openTab} />
          {canHold && (
            <HoldDialog
              open={holding}
              onOpenChange={setHolding}
              holds={data.holds}
            />
          )}
        </div>
      )}
    </PageLayout>
  );
}

/** Stale figures read as "all clear", so a failed refresh says so loudly
 * and says how old they are. */
function RefreshFailed({ at, retry }: { at: number; retry: () => void }) {
  const { t } = useTranslation();
  const format = useFormat();
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center gap-3 rounded-lg border border-destructive/50 bg-destructive/5 px-4 py-2 text-sm"
    >
      <AlertCircle className="h-4 w-4 shrink-0 text-destructive" aria-hidden />
      <span className="flex-1">
        {t('ops.refreshFailed', { time: format.time(at) })}
      </span>
      <Button variant="ghost" size="sm" onClick={retry}>
        {t('common.retry')}
      </Button>
    </div>
  );
}

/**
 * The overview (figures and charts) and each list on a tab of its own, so
 * the figures stay one glance and a long list never pushes them away.
 */
function OpsTabs({
  data,
  tab,
  onOpenTab,
}: {
  data: SystemOverviewResponse;
  tab: PageTab;
  onOpenTab: (tab: PageTab) => void;
}) {
  const { t } = useTranslation();
  const { user } = useAuth();
  // The sources are listed to who may manage contests, as their own route has.
  const canSeeBroadcast = !!user?.permissions.includes(CONTEST_MANAGE);
  const tabs = TABS.filter((id) => id !== 'broadcast' || canSeeBroadcast);
  const errors = data.judging.system_errors.reduce((n, e) => n + e.count, 0);
  const figure: Record<PageTab, number> = {
    overview: 0,
    queue: 0,
    issues: data.client_issues.users,
    errors,
    workers: data.offline_workers,
    logs: 0,
    infra: data.servers.filter((s) => !s.ready).length,
    broadcast: data.alerts
      .filter(
        (a) => a.kind === 'broadcast_silent' || a.kind === 'broadcast_behind',
      )
      .reduce((n, a) => n + (a.count ?? 0), 0),
  };

  return (
    <Tabs value={tab} onValueChange={(v) => onOpenTab(v as PageTab)}>
      <TabsList className="h-auto flex-wrap justify-start">
        {tabs.map((id) => (
          <TabsTrigger key={id} value={id} className="gap-1.5">
            {t(TAB_LABEL[id])}
            {figure[id] > 0 && (
              <span className="rounded-full bg-destructive/10 px-1.5 text-xs tabular-nums text-destructive">
                {figure[id]}
              </span>
            )}
          </TabsTrigger>
        ))}
      </TabsList>
      <TabsContent value="overview" className="space-y-6">
        <PulseTiles data={data} onOpenTab={onOpenTab} />
        <TrendCharts trend={data.judging.trend} />
      </TabsContent>
      <TabsContent value="queue">
        <QueuePanel />
      </TabsContent>
      <TabsContent value="issues">
        <ContestantIssuesPanel />
      </TabsContent>
      <TabsContent value="errors">
        <SystemErrorsPanel />
      </TabsContent>
      <TabsContent value="workers">
        <WorkersPanel data={data} />
      </TabsContent>
      <TabsContent value="logs">
        <LogsPanel servers={data.servers} />
      </TabsContent>
      <TabsContent value="infra">
        <Infrastructure data={data} />
      </TabsContent>
      {canSeeBroadcast && (
        <TabsContent value="broadcast">
          <BroadcastPanel />
        </TabsContent>
      )}
    </Tabs>
  );
}

function Infrastructure({ data }: { data: SystemOverviewResponse }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const canManageDlq = !!user?.permissions.includes(DLQ_MANAGE);
  const isSystemAdmin = !!user?.permissions.includes(SYSTEM_ADMIN);
  return (
    <div className="grid gap-6 lg:grid-cols-2">
      {isSystemAdmin && (
        <div className="lg:col-span-2">
          <LiveUpdatesSwitch />
        </div>
      )}
      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-2 text-base">
            <Inbox className="h-4 w-4" aria-hidden />
            {t('system.queues.title')}
          </CardTitle>
        </CardHeader>
        <CardContent className="space-y-3">
          <QueuesTable />
          {data.dlq_unresolved_count > 0 && canManageDlq && (
            <Button variant="outline" size="sm" asChild>
              <Link to="/admin/dlq">{t('ops.action.openDlq')}</Link>
            </Button>
          )}
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-2 text-base">
            <Network className="h-4 w-4" aria-hidden />
            {t('system.servers.title')}
          </CardTitle>
          <CardDescription>{t('system.servers.description')}</CardDescription>
        </CardHeader>
        <CardContent>
          <ServerReadinessList
            servers={data.servers}
            mixed={data.servers_mixed}
            logsHref={
              isSystemAdmin
                ? (id) => logsHref({ role: 'server', id })
                : undefined
            }
          />
        </CardContent>
      </Card>
    </div>
  );
}

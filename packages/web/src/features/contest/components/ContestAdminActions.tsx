import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady } from '@broccoli/web-sdk/auth';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Slot } from '@broccoli/web-sdk/slot';
import { Button, QueryErrorState } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { AlertTriangle, CheckCircle2 } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router';

import { useContestReadiness } from '@/features/admin/hooks/use-readiness';
import { useContestActions } from '@/features/contest/components/contest-actions';
import { ContestHoldControl } from '@/features/contest/components/ContestHoldControl';
import { ContestPauseControl } from '@/features/contest/components/ContestPauseControl';
import { parseManageTarget } from '@/features/contest/utils/manage-link';
import { phaseHasEnded } from '@/features/contest/utils/status';

export function ContestAdminActions() {
  const { contestId } = useParams();
  const { t } = useTranslation();
  const { user } = useAuth();
  const authReady = useAuthReady();
  const apiClient = useApiClient();
  const navigate = useNavigate();

  const id = Number(contestId);

  const { data: contest } = useQuery({
    queryKey: ['contest', id],
    enabled: authReady && Number.isFinite(id) && id > 0,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}', {
        params: { path: { id } },
      });
      if (error) throw error;
      return data;
    },
    staleTime: 60_000,
  });

  // `?manage=` opens a dialog (see `ContestManageTarget`), so the sidebar or a
  // page elsewhere (a plugin's setup, say) links straight to it.
  const [searchParams, setSearchParams] = useSearchParams();
  const linked = parseManageTarget(searchParams.get('manage'));
  const actions = useContestActions({
    onDeleted: () => navigate('/contests'),
  });
  const { open } = actions;
  // The link is acted on once: `open` changes on every render, and the URL
  // drops `manage` only when the router's transition commits, so without
  // this each render would open the dialog again and loop.
  const handled = useRef<string | null>(null);
  useEffect(() => {
    if (!linked) {
      handled.current = null;
      return;
    }
    if (!contest || handled.current === linked) return;
    handled.current = linked;
    if (linked === 'seats') open('participants', contest, { tab: 'seats' });
    else {
      const plugin = searchParams.get('plugin');
      const namespace = searchParams.get('namespace');
      open(linked, contest, {
        settings:
          plugin && namespace ? { pluginId: plugin, namespace } : undefined,
      });
    }
    setSearchParams(
      (params) => {
        for (const key of ['manage', 'plugin', 'namespace']) params.delete(key);
        return params;
      },
      { replace: true },
    );
  }, [linked, contest, open, searchParams, setSearchParams]);

  if (!user?.permissions?.includes(CONTEST_MANAGE) || !contest) return null;

  return (
    <div className="flex flex-col gap-1 rounded-lg border p-4">
      <h2 className="mb-1 text-sm font-semibold">{t('admin.actions')}</h2>
      {!phaseHasEnded(contest.phase) && (
        <ContestReadinessLine
          contestId={contest.id}
          onOpen={() => open('problems', contest)}
        />
      )}
      <ContestPauseControl contest={contest} />
      <ContestHoldControl contest={contest} />
      <Slot name="contest.admin.actions" className="contents" />
      {actions.actionsFor(contest).map((action) => (
        <Button
          key={action.id}
          variant="ghost"
          size="sm"
          className={
            action.destructive
              ? 'h-8 w-full justify-start gap-2 text-xs text-destructive hover:text-destructive'
              : 'h-8 w-full justify-start gap-2 text-xs'
          }
          onClick={action.run}
        >
          <action.icon className="h-3.5 w-3.5" />
          {action.label}
        </Button>
      ))}
      {actions.dialogs}
    </div>
  );
}

/**
 * Whether the contest can run as set up, in one line; when it cannot, a
 * button that opens its problems, where everything it lacks is listed.
 */
function ContestReadinessLine({
  contestId,
  onOpen,
}: {
  contestId: number;
  onOpen: () => void;
}) {
  const { t } = useTranslation();
  const state = useQueryState(useContestReadiness(contestId));
  // A check that failed says so: it is never read as nothing to fix.
  if (state.status === 'error') {
    return <QueryErrorState state={state} className="px-3 py-1" />;
  }
  const readiness = loadedData(state);
  if (!readiness) return null;
  if (readiness.ready) {
    return (
      <p className="flex items-center gap-2 px-3 pb-1 text-xs text-emerald-700 dark:text-emerald-400">
        <CheckCircle2 className="h-3.5 w-3.5" />
        {t('admin.readiness.contestReadyShort')}
      </p>
    );
  }
  return (
    <Button
      variant="ghost"
      size="sm"
      className="h-8 w-full justify-start gap-2 text-xs text-amber-700 hover:text-amber-700 dark:text-amber-400"
      onClick={onOpen}
    >
      <AlertTriangle className="h-3.5 w-3.5" />
      {t('admin.readiness.contestNotReadyShort')}
    </Button>
  );
}

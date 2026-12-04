import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, useAuthReady } from '@broccoli/web-sdk/auth';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Slot } from '@broccoli/web-sdk/slot';
import { Button, QueryErrorState } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import {
  AlertTriangle,
  CheckCircle2,
  Flame,
  List,
  Pencil,
  Trash2,
  Users,
} from 'lucide-react';
import { useState } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router';

import {
  ContestFormDialog,
  ContestProblemsDialog,
  useDeleteContestConfirm,
} from '@/features/admin/components/AdminContestsTab';
import {
  ManageParticipantsDialog,
  type ParticipantsTab,
} from '@/features/admin/components/ManageParticipantsDialog';
import { useContestReadiness } from '@/features/admin/hooks/use-readiness';
import { ContestPauseControl } from '@/features/contest/components/ContestPauseControl';
import { PrewarmDialog } from '@/features/contest/components/PrewarmDialog';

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

  const [editOpen, setEditOpen] = useState(false);
  const [problemsOpen, setProblemsOpen] = useState(false);
  // `?manage=participants` or `?manage=seats` opens the participants dialog
  // on that tab, so a page elsewhere (a plugin's setup, say) links straight
  // to it.
  const [searchParams, setSearchParams] = useSearchParams();
  const manage = searchParams.get('manage');
  const linkedTab: ParticipantsTab | null =
    manage === 'seats'
      ? 'seats'
      : manage === 'participants'
        ? 'enrolled'
        : null;
  const [participantsOpenLocal, setParticipantsOpen] = useState(false);
  const participantsOpen = participantsOpenLocal || linkedTab !== null;
  const closeParticipants = (open: boolean) => {
    setParticipantsOpen(open);
    if (!open && linkedTab !== null) {
      setSearchParams(
        (params) => {
          params.delete('manage');
          return params;
        },
        { replace: true },
      );
    }
  };
  const [warmOpen, setWarmOpen] = useState(false);
  const [confirmDelete, deleteDialog] = useDeleteContestConfirm();

  if (!user?.permissions?.includes(CONTEST_MANAGE) || !contest) return null;

  return (
    <div className="flex flex-col gap-1 rounded-lg border p-4">
      <p className="mb-1 text-[10px] font-semibold uppercase tracking-[0.15em] text-muted-foreground">
        {t('admin.actions')}
      </p>
      <ContestReadinessLine
        contestId={contest.id}
        onOpen={() => setProblemsOpen(true)}
      />
      <ContestPauseControl contest={contest} />
      <Slot name="contest.admin.actions" className="contents" />
      <Button
        variant="ghost"
        size="sm"
        className="w-full justify-start gap-2 h-8 text-xs"
        onClick={() => setProblemsOpen(true)}
      >
        <List className="h-3.5 w-3.5" />
        {t('admin.contestProblems')}
      </Button>
      <Button
        variant="ghost"
        size="sm"
        className="w-full justify-start gap-2 h-8 text-xs"
        onClick={() => setParticipantsOpen(true)}
      >
        <Users className="h-3.5 w-3.5" />
        {t('admin.bulkParticipantsAction')}
      </Button>
      <Button
        variant="ghost"
        size="sm"
        className="w-full justify-start gap-2 h-8 text-xs"
        onClick={() => setWarmOpen(true)}
      >
        <Flame className="h-3.5 w-3.5" />
        {t('admin.warmCaches')}
      </Button>
      <Button
        variant="ghost"
        size="sm"
        className="w-full justify-start gap-2 h-8 text-xs"
        onClick={() => setEditOpen(true)}
      >
        <Pencil className="h-3.5 w-3.5" />
        {t('admin.edit')}
      </Button>
      <Button
        variant="ghost"
        size="sm"
        className="w-full justify-start gap-2 h-8 text-xs text-destructive hover:text-destructive"
        onClick={() => confirmDelete(contest, () => navigate('/contests'))}
      >
        <Trash2 className="h-3.5 w-3.5" />
        {t('admin.delete')}
      </Button>

      <ContestFormDialog
        contest={contest}
        open={editOpen}
        onOpenChange={setEditOpen}
      />
      <ContestProblemsDialog
        contest={contest}
        open={problemsOpen}
        onOpenChange={setProblemsOpen}
      />
      <ManageParticipantsDialog
        contest={contest}
        open={participantsOpen}
        onOpenChange={closeParticipants}
        initialTab={linkedTab ?? 'enrolled'}
      />
      <PrewarmDialog
        contestId={id}
        open={warmOpen}
        onOpenChange={setWarmOpen}
      />
      {deleteDialog}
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

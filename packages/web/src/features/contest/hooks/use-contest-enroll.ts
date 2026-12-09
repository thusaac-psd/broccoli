import {
  parseApiError,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { isAlreadyDone, useIdempotentRequest } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_ASSIST } from '@broccoli/web-sdk/permissions';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';

import {
  type ContestPhase,
  phaseHasEnded,
  phaseHasStarted,
} from '@/features/contest/utils/status';
import { toastUnsettled } from '@/lib/idempotency-feedback';

type ContestEnrollState = {
  is_public: boolean;
  /** Where the contest is now, on the server's word. */
  phase: ContestPhase;
};

export function useContestEnroll({
  contestId,
  contest,
  canManageContest,
}: {
  contestId: number;
  contest?: ContestEnrollState;
  canManageContest: boolean;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const sendIdempotent = useIdempotentRequest();
  // Staff who assist (runners) work the contest and never compete in it.
  const { user } = useAuth();
  const isStaff =
    canManageContest || !!user?.permissions.includes(CONTEST_ASSIST);

  const invalidateEnrollment = () => {
    queryClient.invalidateQueries({ queryKey: ['contest', contestId] });
    queryClient.invalidateQueries({
      queryKey: ['contest-my-info', contestId],
    });
  };

  const enrollMutation = useMutation({
    mutationFn: async () => {
      const { error } = await sendIdempotent({ contestId }, (key) =>
        apiClient.POST('/contests/{id}/register', {
          headers: { 'Idempotency-Key': key },
          params: { path: { id: contestId } },
        }),
      );
      if (error && !isAlreadyDone(error)) throw error;
    },
    onSuccess: () => {
      toast.success(t('toast.contest.enrolled'));
      invalidateEnrollment();
      queryClient.invalidateQueries({ queryKey: ['dashboard-contests'] });
    },
    onError: (error: unknown) => {
      // The refetched status shows whether the earlier attempt enrolled.
      if (
        toastUnsettled(error, t, {
          refetch: invalidateEnrollment,
          outcomeUnknownKey: 'toast.contest.enrollOutcomeUnknown',
        })
      ) {
        return;
      }
      if (parseApiError(error)?.code === 'CONFLICT') {
        toast.success(t('toast.contest.enrolled'));
        invalidateEnrollment();
        return;
      }
      toast.error(errorMessage(error, t('toast.contest.enrollError')));
    },
  });

  const unregisterMutation = useMutation({
    mutationFn: async () => {
      const { error } = await apiClient.DELETE('/contests/{id}/register', {
        params: { path: { id: contestId } },
      });
      if (error) throw error;
    },
    onSuccess: () => {
      toast.success(t('toast.contest.unregistered'));
      invalidateEnrollment();
      queryClient.invalidateQueries({ queryKey: ['dashboard-contests'] });
    },
    onError: (error: unknown) => {
      toast.error(errorMessage(error, t('toast.contest.unregisterError')));
    },
  });

  const { data: myInfo } = useQuery({
    queryKey: ['contest-my-info', contestId],
    enabled: !!contest && !canManageContest,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}/me', {
        params: { path: { id: contestId } },
      });
      if (error) throw error;
      return data;
    },
  });

  const hasMyInfo = myInfo !== undefined;
  const isRegistered = Boolean(myInfo?.is_registered);
  const hasEnded = contest ? phaseHasEnded(contest.phase) : true;
  // The server refuses to unregister once the contest has started, because
  // standings are built from registrations.
  const hasStarted = contest ? phaseHasStarted(contest.phase) : true;

  const canShowEnrollCard =
    !!contest &&
    hasMyInfo &&
    !isStaff &&
    contest.is_public &&
    !isRegistered &&
    !hasEnded;

  const canShowUnregisterButton =
    !!contest &&
    hasMyInfo &&
    !canManageContest &&
    contest.is_public &&
    isRegistered &&
    !hasStarted;

  return {
    canShowEnrollCard,
    canShowUnregisterButton,
    enroll: () => enrollMutation.mutate(),
    unregister: () => unregisterMutation.mutate(),
    isPending: enrollMutation.isPending,
    isUnregistering: unregisterMutation.isPending,
  };
}

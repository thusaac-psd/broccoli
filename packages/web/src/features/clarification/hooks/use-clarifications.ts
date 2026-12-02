import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import type { CreateClarificationBody } from '@broccoli/web-sdk/clarification';
import {
  isAlreadyDone,
  pollInterval,
  useIdempotentRequest,
} from '@broccoli/web-sdk/hooks';
import type { I18nContextValue } from '@broccoli/web-sdk/i18n';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { livePace, useLiveRefresh } from '@broccoli/web-sdk/live';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';

import { toastUnsettled } from '@/lib/idempotency-feedback';

import {
  createClarification,
  fetchClarifications,
  replyClarification,
  resolveClarification,
  toggleReplyPublic,
} from '../api/api';

/** An earlier send already posted it (its response was lost): a success. */
function treatAlreadyDoneAsPosted(error: unknown): null {
  if (isAlreadyDone(error)) return null;
  throw error;
}

/**
 * An earlier send may have posted it, or is still posting it. No refetch is
 * needed here: `onSettled` refetches the list, which shows whether it was.
 */
function reportedUnsettled(error: unknown, t: I18nContextValue['t']): boolean {
  return toastUnsettled(error, t, {
    outcomeUnknownKey: 'clarification.outcomeUnknown',
  });
}

/** How often the open Q&A page asks for the clarifications. */
export const QA_PAGE_POLL_MS = 5_000;

/**
 * How often the rest of a contest's pages ask, to raise the Q&A badge and
 * toast what is new: slower than the Q&A page, since every contestant on
 * every page asks.
 */
export const CONTEST_PAGE_POLL_MS = 30_000;

/**
 * A contest's clarifications. One observer polls them, at `pace`: the
 * contest layout's (`ClarificationNotices`), on every page of the contest.
 * Every other reader passes `false`, so it shares that poll instead of
 * starting one of its own. That observer also hears of each change live,
 * and while it does, polls `LIVE_POLL_FACTOR` times as seldom.
 */
export function useClarifications(
  contestId: number,
  enabled: boolean,
  pace: number | false,
) {
  const apiClient = useApiClient();
  const queryKey = ['contest-clarifications', contestId];
  const live = useLiveRefresh(
    enabled && pace !== false ? contestId : null,
    'clarifications',
    queryKey,
  );
  const shown = livePace(live, pace);
  return useQuery({
    queryKey,
    queryFn: () => fetchClarifications(apiClient, contestId),
    enabled,
    ...(shown === false ? {} : { refetchInterval: pollInterval(shown) }),
  });
}

export function useCreateClarification(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  // The key follows the clarification's content: a retry of the same text
  // reuses it, an edited one gets a fresh key.
  const sendIdempotent = useIdempotentRequest();
  return useMutation({
    mutationFn: (body: CreateClarificationBody) =>
      sendIdempotent({ contestId, body }, (key) =>
        createClarification(apiClient, contestId, body, key),
      ).catch(treatAlreadyDoneAsPosted),
    onSuccess: () => {
      toast.success(t('clarification.submitSuccess'));
    },
    onError: (error: unknown) => {
      if (reportedUnsettled(error, t)) return;
      toast.error(errorMessage(error, t('clarification.submitError')));
    },
    onSettled: () => {
      queryClient.invalidateQueries({
        queryKey: ['contest-clarifications', contestId],
      });
    },
  });
}

export function useReplyClarification(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const sendIdempotent = useIdempotentRequest();
  return useMutation({
    mutationFn: (payload: { clarificationId: number; content: string }) =>
      sendIdempotent({ contestId, ...payload }, (key) =>
        replyClarification(
          apiClient,
          contestId,
          payload.clarificationId,
          { content: payload.content, is_public: false },
          key,
        ),
      ).catch(treatAlreadyDoneAsPosted),
    onSuccess: () => {
      toast.success(t('clarification.replySuccess'));
    },
    onError: (error: unknown) => {
      if (reportedUnsettled(error, t)) return;
      toast.error(errorMessage(error, t('clarification.replyError')));
    },
    onSettled: () => {
      queryClient.invalidateQueries({
        queryKey: ['contest-clarifications', contestId],
      });
    },
  });
}

export function useResolveClarification(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (payload: { clarificationId: number; resolved: boolean }) =>
      resolveClarification(apiClient, contestId, payload.clarificationId, {
        resolved: payload.resolved,
      }),
    onSuccess: (_data, variables) => {
      toast.success(
        variables.resolved
          ? t('clarification.resolved')
          : t('clarification.reopened'),
      );
    },
    onError: (error: unknown) => {
      toast.error(errorMessage(error, t('clarification.resolveError')));
    },
    onSettled: () => {
      queryClient.invalidateQueries({
        queryKey: ['contest-clarifications', contestId],
      });
    },
  });
}

export function useToggleReplyPublic(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (payload: { clarificationId: number; replyId: number }) =>
      toggleReplyPublic(
        apiClient,
        contestId,
        payload.clarificationId,
        payload.replyId,
      ),
    onSuccess: (data) => {
      toast.success(
        data.is_public
          ? t('clarification.madePublic')
          : t('clarification.madePrivate'),
      );
    },
    onError: (error: unknown) => {
      toast.error(errorMessage(error, t('clarification.toggleError')));
    },
    onSettled: () => {
      queryClient.invalidateQueries({
        queryKey: ['contest-clarifications', contestId],
      });
    },
  });
}

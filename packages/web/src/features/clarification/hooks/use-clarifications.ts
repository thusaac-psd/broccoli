import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import type { CreateClarificationBody } from '@broccoli/web-sdk/clarification';
import { isAlreadyDone, useIdempotentRequest } from '@broccoli/web-sdk/hooks';
import type { I18nContextValue } from '@broccoli/web-sdk/i18n';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';

import { toastUnsettled } from '@/lib/idempotency-feedback';

import {
  answerClarifications,
  claimClarification,
  createClarification,
  createClarificationTemplate,
  deleteClarificationTemplate,
  fetchClarificationJudges,
  fetchClarifications,
  fetchClarificationTemplates,
  pinClarification,
  replyClarification,
  resolveClarification,
  setProblemJudges,
  setReplyPublic,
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
 * How long a live change waits before the list is read again: longer than
 * the server keeps a contest's public threads for every viewer
 * (`PUBLIC_THREADS_MAX_AGE`, 2 s), so a change made on another server shows
 * in the read instead of the copy from before it.
 */
const PUBLIC_THREADS_TURNOVER_MS = 2_500;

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
  return useLiveQuery({
    queryKey: ['contest-clarifications', contestId],
    queryFn: () => fetchClarifications(apiClient, contestId),
    enabled,
    pace,
    live: {
      channel: pace === false ? null : contestChannel(contestId),
      topics: 'clarifications',
      minDelayMs: PUBLIC_THREADS_TURNOVER_MS,
    },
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
    mutationFn: (payload: {
      clarificationId: number;
      content: string;
      /** Staff only: publish the reply, and its question, to everyone. */
      isPublic?: boolean;
      /** Mark the thread answered with the reply. */
      resolve?: boolean;
    }) =>
      sendIdempotent({ contestId, ...payload }, (key) =>
        replyClarification(
          apiClient,
          contestId,
          payload.clarificationId,
          {
            content: payload.content,
            is_public: payload.isPublic ?? false,
            resolve: payload.resolve ?? false,
          },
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

export function useSetReplyPublic(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (payload: {
      clarificationId: number;
      replyId: number;
      isPublic: boolean;
    }) =>
      setReplyPublic(
        apiClient,
        contestId,
        payload.clarificationId,
        payload.replyId,
        payload.isPublic,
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

const listKey = (contestId: number) => ['contest-clarifications', contestId];

/**
 * Claims a question for the signed-in judge, or releases it. Quiet: a claim
 * is a signal to the other judges, not news for the one making it.
 */
export function useClaimClarification(contestId: number) {
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (payload: { clarificationId: number; claimed: boolean }) =>
      claimClarification(
        apiClient,
        contestId,
        payload.clarificationId,
        payload.claimed,
      ),
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: listKey(contestId) });
    },
  });
}

/** Pins an announcement on top of every contestant's Q&A, or unpins it. */
export function usePinClarification(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (payload: { clarificationId: number; pinned: boolean }) =>
      pinClarification(
        apiClient,
        contestId,
        payload.clarificationId,
        payload.pinned,
      ),
    onSuccess: (data) => {
      toast.success(
        data.pinned_at != null
          ? t('clarification.pin.pinned')
          : t('clarification.pin.unpinned'),
      );
    },
    onError: (error: unknown) => {
      toast.error(errorMessage(error, t('clarification.pin.error')));
    },
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: listKey(contestId) });
    },
  });
}

/** Sends one answer to several questions at once. */
export function useAnswerClarifications(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const sendIdempotent = useIdempotentRequest();
  return useMutation({
    mutationFn: (body: {
      clarification_ids: number[];
      content: string;
      publish: boolean;
      resolve: boolean;
    }) =>
      sendIdempotent({ contestId, answer: body }, (key) =>
        answerClarifications(apiClient, contestId, body, key),
      ).catch(treatAlreadyDoneAsPosted),
    onSuccess: (_data, body) => {
      toast.success(
        t('clarification.desk.answeredMany', {
          count: body.clarification_ids.length,
        }),
      );
    },
    onError: (error: unknown) => {
      if (reportedUnsettled(error, t)) return;
      toast.error(errorMessage(error, t('clarification.replyError')));
    },
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: listKey(contestId) });
    },
  });
}

const templatesKey = (contestId: number) => [
  'contest-clarification-templates',
  contestId,
];

/** The canned replies a contest's judges share. */
export function useClarificationTemplates(contestId: number, enabled = true) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: templatesKey(contestId),
    queryFn: () => fetchClarificationTemplates(apiClient, contestId),
    enabled,
  });
}

export function useCreateClarificationTemplate(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: { title: string; content: string }) =>
      createClarificationTemplate(apiClient, contestId, body),
    onSuccess: () => {
      toast.success(t('clarification.canned.saved'));
    },
    onError: (error: unknown) => {
      toast.error(errorMessage(error, t('clarification.canned.saveError')));
    },
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: templatesKey(contestId) });
    },
  });
}

export function useDeleteClarificationTemplate(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (templateId: number) =>
      deleteClarificationTemplate(apiClient, contestId, templateId),
    onError: (error: unknown) => {
      toast.error(errorMessage(error, t('clarification.canned.deleteError')));
    },
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: templatesKey(contestId) });
    },
  });
}

const judgesKey = (contestId: number) => [
  'contest-clarification-judges',
  contestId,
];

/**
 * Who answers the questions about which problem, and which the viewer is
 * assigned: a judge assigned to any problem answers only those and the
 * general questions.
 */
export function useClarificationJudges(contestId: number, enabled = true) {
  const apiClient = useApiClient();
  return useQuery({
    queryKey: judgesKey(contestId),
    queryFn: () => fetchClarificationJudges(apiClient, contestId),
    enabled,
  });
}

export function useSetProblemJudges(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({
      problemId,
      userIds,
    }: {
      problemId: number;
      userIds: number[];
    }) => setProblemJudges(apiClient, contestId, problemId, userIds),
    onSuccess: (data) => {
      queryClient.setQueryData(judgesKey(contestId), data);
    },
    onError: (error: unknown) => {
      toast.error(errorMessage(error, t('clarification.judges.saveError')));
    },
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: judgesKey(contestId) });
      queryClient.invalidateQueries({ queryKey: listKey(contestId) });
    },
  });
}

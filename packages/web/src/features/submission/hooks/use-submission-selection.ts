import {
  API_LIMITS,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import { isStaff, SUBMISSION_REJUDGE } from '@broccoli/web-sdk/permissions';
import type { SubmissionSummary } from '@broccoli/web-sdk/submission';
import { useMutation } from '@tanstack/react-query';
import { useState } from 'react';
import { toast } from 'sonner';

interface SubmissionSelectionOptions {
  /** How many submissions the list's current filters match, once known. */
  matchingCount: number | undefined;
  /**
   * Every submission the list's current filters match, on all pages: read
   * only when the viewer selects them all, since a contest has thousands.
   */
  fetchMatching: () => Promise<SubmissionSummary[]>;
}

/**
 * Selecting rows of a submission list, for staff: a selection that may span
 * pages and filters, opening two of them side by side, and queueing a
 * rejudge (when the viewer may rejudge). Every submission list uses this one
 * owner of the flow, rendered with `SubmissionSelectionBar` and
 * `tableSelection`.
 */
export function useSubmissionSelection({
  matchingCount,
  fetchMatching,
}: SubmissionSelectionOptions) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const canRejudge = !!user?.permissions.includes(SUBMISSION_REJUDGE);
  const allowed = canRejudge || (!!user && isStaff(user.permissions));
  const [selected, setSelected] = useState<ReadonlySet<number>>(
    () => new Set(),
  );
  const [applyImmediately, setApplyImmediately] = useState(true);

  const selectMatching = useMutation({
    mutationFn: async () => (await fetchMatching()).map((s) => s.id),
    onSuccess: (ids) => setChecked(ids, true),
    onError: (error: unknown) => {
      toast.error(errorMessage(error, t('submissions.selectMatchingError')));
    },
  });

  const rejudge = useMutation({
    mutationFn: async (submissionIds: number[]) => {
      // One request takes a bounded number. Each part queued leaves the
      // selection at once, so after a failure only the rest is sent again.
      let queued = 0;
      for (
        let at = 0;
        at < submissionIds.length;
        at += API_LIMITS.bulkRejudgeMax
      ) {
        const part = submissionIds.slice(at, at + API_LIMITS.bulkRejudgeMax);
        const { data, error } = await apiClient.POST(
          '/submissions/bulk-rejudge',
          {
            body: {
              submission_ids: part,
              apply_immediately: applyImmediately,
            },
          },
        );
        if (error) throw error;
        queued += data.queued;
        setChecked(part, false);
      }
      return queued;
    },
    onSuccess: (queued) => {
      toast.success(t('submissions.bulkRejudge.queued', { count: queued }));
    },
    onSettled: () => announceChange('judgements'),
  });

  const setChecked = (ids: number[], checked: boolean) =>
    setSelected((prev) =>
      checked ? including(prev, ids) : without(prev, ids),
    );

  return {
    allowed,
    canRejudge,
    selected,
    matchingCount,
    selectMatching: () => selectMatching.mutate(),
    selectingMatching: selectMatching.isPending,
    clear: () => setSelected(new Set()),
    applyImmediately,
    setApplyImmediately,
    pending: rejudge.isPending,
    /**
     * Queues a rejudge of the selection; the confirm dialog it runs from
     * shows a failure (`failureMessage`).
     */
    submit: () => rejudge.mutateAsync([...selected]),
    failureMessage: t('submissions.bulkRejudge.error'),
    /** Props that make a `SubmissionsTable` selectable for this viewer. */
    tableSelection: allowed
      ? {
          selectable: true,
          selectedSubmissionIds: selected,
          onToggleSubmissionSelection: (id: number, checked: boolean) =>
            setChecked([id], checked),
          onToggleSelectVisible: setChecked,
        }
      : {},
  };
}

export type SubmissionSelection = ReturnType<typeof useSubmissionSelection>;

function including(set: ReadonlySet<number>, ids: number[]) {
  const next = new Set(set);
  for (const id of ids) next.add(id);
  return next;
}

function without(set: ReadonlySet<number>, ids: number[]) {
  const next = new Set(set);
  for (const id of ids) next.delete(id);
  return next;
}

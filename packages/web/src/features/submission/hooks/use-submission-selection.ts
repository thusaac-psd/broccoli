import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { isStaff, SUBMISSION_REJUDGE } from '@broccoli/web-sdk/permissions';
import type { SubmissionSummary } from '@broccoli/web-sdk/submission';
import {
  type QueryKey,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query';
import { useState } from 'react';
import { toast } from 'sonner';

interface SubmissionSelectionOptions {
  /**
   * Identifies the list's current filters: the submissions they match are
   * fetched once per key while anything is selected.
   */
  filterKey: QueryKey;
  /** Every submission the list's current filters match, on all pages. */
  fetchMatching: () => Promise<SubmissionSummary[]>;
  /** The list's own queries, refetched once a rejudge is queued. */
  listKey: QueryKey;
}

/**
 * Selecting rows of a submission list, for staff: a selection that may span
 * pages and filters, opening two of them side by side, and queueing a
 * rejudge (when the viewer may rejudge). Every submission list uses this one
 * owner of the flow, rendered with `SubmissionSelectionBar` and
 * `tableSelection`.
 */
export function useSubmissionSelection({
  filterKey,
  fetchMatching,
  listKey,
}: SubmissionSelectionOptions) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const canRejudge = !!user?.permissions.includes(SUBMISSION_REJUDGE);
  const allowed = canRejudge || (!!user && isStaff(user.permissions));
  const [selected, setSelected] = useState<ReadonlySet<number>>(
    () => new Set(),
  );
  const [applyImmediately, setApplyImmediately] = useState(true);

  const matchingKey = [
    'submission-selection-matching',
    viewerCacheKey(user),
    filterKey,
  ];
  const matching = useQuery({
    queryKey: matchingKey,
    enabled: allowed && selected.size > 0,
    queryFn: async () => (await fetchMatching()).map((s) => s.id),
  });
  const matchingIds = matching.data;

  const rejudge = useMutation({
    mutationFn: async (submissionIds: number[]) => {
      const { data, error } = await apiClient.POST(
        '/submissions/bulk-rejudge',
        {
          body: {
            submission_ids: submissionIds,
            apply_immediately: applyImmediately,
          },
        },
      );
      if (error) throw error;
      return data;
    },
    onSuccess: async (data, submissionIds) => {
      toast.success(
        t('submissions.bulkRejudge.queued', { count: data.queued }),
      );
      setSelected((prev) => without(prev, submissionIds));
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: listKey }),
        queryClient.invalidateQueries({
          queryKey: ['submission-selection-matching'],
        }),
      ]);
    },
  });

  const setChecked = (ids: number[], checked: boolean) =>
    setSelected((prev) =>
      checked ? including(prev, ids) : without(prev, ids),
    );

  return {
    allowed,
    canRejudge,
    selected,
    /** Every submission the filters match, once loaded. */
    matchingIds,
    allMatching:
      !!matchingIds &&
      matchingIds.length > 0 &&
      matchingIds.every((id) => selected.has(id)),
    selectMatching: () => matchingIds && setChecked(matchingIds, true),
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

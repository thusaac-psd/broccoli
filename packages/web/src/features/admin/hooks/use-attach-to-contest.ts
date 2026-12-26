import { errorKind, useApiClient } from '@broccoli/web-sdk/api';
import type { ContestProblem } from '@broccoli/web-sdk/contest';
import {
  idempotencyOutcome,
  useIdempotentRequest,
} from '@broccoli/web-sdk/hooks';
import { useCallback } from 'react';

import { nextProblemLabel } from '@/features/contest/utils/problem-label';

/**
 * How attaching a problem to a contest went. `unsettled`: an earlier attempt
 * is still running, was cut off or got no answer, so it may or may not be in the contest.
 */
export type AttachOutcome = 'attached' | 'failed' | 'unsettled';

/**
 * Attaches a problem to a contest under `label`, or under the contest's next
 * free label when none is given.
 */
export function useAttachToContest(): (
  contestId: number,
  problemId: number,
  label?: string,
) => Promise<AttachOutcome> {
  const apiClient = useApiClient();
  const sendIdempotent = useIdempotentRequest();
  return useCallback(
    async (contestId, problemId, label) => {
      let chosen = label;
      if (!chosen) {
        const { data: existing, error } = await apiClient
          .GET('/contests/{id}/problems', {
            params: { path: { id: contestId } },
          })
          .catch((error: unknown) => ({ data: undefined, error }));
        if (error || !existing) return 'failed';
        chosen = nextProblemLabel(
          new Set(existing.map((p: ContestProblem) => p.label)),
        );
      }
      if (!chosen) return 'failed';
      const body = { problem_id: problemId, label: chosen };
      const { error } = await sendIdempotent(
        { contestId, body },
        (key) =>
          apiClient.POST('/contests/{id}/problems', {
            headers: { 'Idempotency-Key': key },
            params: { path: { id: contestId } },
            body,
          }),
        // No answer came: the problem may be in the contest all the same.
      ).catch((error: unknown) => ({ error }));
      if (!error) return 'attached';
      if (errorKind(error) === 'network') return 'unsettled';
      switch (idempotencyOutcome(error)) {
        case 'already-done':
          return 'attached';
        case 'outcome-unknown':
        case 'in-progress':
          return 'unsettled';
        case null:
          return 'failed';
      }
    },
    [apiClient, sendIdempotent],
  );
}

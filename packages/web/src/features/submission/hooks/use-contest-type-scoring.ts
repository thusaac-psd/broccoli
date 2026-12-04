import { useRegistries } from '@broccoli/web-sdk/hooks';
import { useCallback } from 'react';

import {
  type ContestTypeScoring,
  contestTypeScoring,
} from '@/features/submission/utils/score-display';

/**
 * How a submission of a contest type is scored ({@link ContestTypeScoring}):
 * `pass_fail` for a type its plugin registered as pass or fail, whose score
 * says nothing its verdict does not, `unknown` until the registries load
 * and for a type no plugin registers now, and `unavailable` when they failed
 * to load.
 */
export function useContestTypeScoring(): (
  contestType: string | null,
) => ContestTypeScoring {
  const { data, isError } = useRegistries();
  return useCallback(
    (contestType: string | null) =>
      !data && isError
        ? 'unavailable'
        : contestTypeScoring(data?.contest_type_handlers, contestType),
    [data, isError],
  );
}

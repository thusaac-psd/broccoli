import { useRegistries } from '@broccoli/web-sdk/hooks';
import { useCallback } from 'react';

import { contestTypeScores } from '@/features/submission/utils/score-display';

/**
 * Whether a submission of a contest type has a score worth showing: false
 * for a type its plugin registered as pass or fail (`pass_fail`), whose
 * score says nothing its verdict does not. True until the registries load,
 * and for a type no plugin registers.
 */
export function useScoredContestType(): (contestType: string) => boolean {
  const { data } = useRegistries();
  return useCallback(
    (contestType: string) =>
      contestTypeScores(data?.contest_type_handlers, contestType),
    [data],
  );
}

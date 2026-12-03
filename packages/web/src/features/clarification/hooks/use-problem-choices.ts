import { useAuth } from '@broccoli/web-sdk/auth';
import { contestProblemTitle } from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useProblemPresentation } from '@broccoli/web-sdk/problem';
import { useMemo } from 'react';

import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';

export interface ProblemChoice {
  id: number;
  /** What a chip shows: the label ("A"), or the title where labels are hidden. */
  short: string;
  /** The full name: "A. Two Sum". */
  long: string;
}

/**
 * The contest's problems as clarifications name them, and a lookup by id.
 * A problem the viewer cannot see (or one removed from the contest) has no
 * entry, and a clarification about it reads as about the contest in general.
 */
export function useProblemChoices(contestId: number) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { hideLabels } = useProblemPresentation(contestId, user?.id);
  // A problem list that failed to load leaves only "General" to pick; the
  // sidebar offers to load it again.
  const { data, isError } = useContestProblems(contestId);
  return useMemo(() => {
    const choices: ProblemChoice[] = (isError || !data ? [] : data).map((p) => {
      const title = contestProblemTitle(p, t);
      return {
        id: p.problem_id,
        short: hideLabels ? title : p.label,
        long: hideLabels ? title : `${p.label}. ${title}`,
      };
    });
    const byId = new Map(choices.map((c) => [c.id, c]));
    return { choices, byId, failed: isError };
  }, [data, isError, hideLabels, t]);
}

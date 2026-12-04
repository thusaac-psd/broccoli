import { useAuth } from '@broccoli/web-sdk/auth';
import { contestProblemTitle } from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useProblemPresentation } from '@broccoli/web-sdk/problem';
import { QueryView, Skeleton } from '@broccoli/web-sdk/ui';
import { ChevronRight } from 'lucide-react';
import { Link } from 'react-router';

import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';

export function ContestProblemsCard({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { hideLabels } = useProblemPresentation(contestId, user?.id);
  const problemsQuery = useContestProblems(contestId);
  const { awaitingStart } = problemsQuery;

  return (
    <div>
      <h2 className="mb-2 text-sm font-semibold">{t('contests.problems')}</h2>
      {awaitingStart ? (
        <div className="text-sm text-muted-foreground">
          {t('contests.problemsAvailableAfterStart')}
        </div>
      ) : (
        <QueryView
          query={problemsQuery}
          loading={
            <div className="space-y-2">
              <Skeleton className="h-9 w-full" />
              <Skeleton className="h-9 w-full" />
              <Skeleton className="h-9 w-full" />
            </div>
          }
          failure={t('contests.loadProblemsError')}
          isEmpty={(problems) => problems.length === 0}
          empty={
            <div className="text-sm text-muted-foreground">
              {t('problems.empty')}
            </div>
          }
        >
          {(problems) => (
            <div className="rounded-lg border overflow-hidden">
              <table className="w-full text-sm">
                <thead>
                  <tr className="border-b bg-muted/50">
                    {!hideLabels && (
                      <th className="w-12 px-3 py-2 text-left text-xs font-medium text-muted-foreground">
                        {t('problems.label')}
                      </th>
                    )}
                    <th className="px-3 py-2 text-left text-xs font-medium text-muted-foreground">
                      {t('problems.titleColumn')}
                    </th>
                    <th className="w-10" />
                  </tr>
                </thead>
                <tbody className="divide-y">
                  {problems.map((p) => (
                    <tr
                      key={p.problem_id}
                      className="group transition-colors hover:bg-muted/50"
                    >
                      {!hideLabels && (
                        <td className="px-3 py-2">
                          <span className="inline-flex size-6 items-center justify-center rounded bg-muted font-mono text-xs font-semibold">
                            {p.label}
                          </span>
                        </td>
                      )}
                      <td className="px-3 py-2">
                        <Link
                          to={`/contests/${contestId}/problems/${p.problem_id}`}
                          className="font-medium group-hover:text-primary transition-colors"
                        >
                          {contestProblemTitle(p, t)}
                        </Link>
                      </td>
                      <td className="px-2 py-2">
                        <ChevronRight className="h-4 w-4 text-muted-foreground group-hover:text-primary transition-colors" />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </QueryView>
      )}
    </div>
  );
}

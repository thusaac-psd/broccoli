import { useAuth } from '@broccoli/web-sdk/auth';
import { contestProblemTitle } from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useProblemPresentation } from '@broccoli/web-sdk/problem';
import {
  QueryView,
  Skeleton,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ChevronRight } from 'lucide-react';
import { Link } from 'react-router';

import { ProblemProgressMark } from '@/features/contest/components/ProblemProgressMark';
import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';
import { useContestProgress } from '@/features/contest/hooks/use-contest-progress';
import {
  useCanReadReport,
  useProblemNumbers,
} from '@/features/contest-report/hooks';
import type { ReportProblem } from '@/features/contest-report/report-model';

export function ContestProblemsCard({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { hideLabels } = useProblemPresentation(contestId, user?.id);
  const problemsQuery = useContestProblems(contestId);
  const { awaitingStart } = problemsQuery;
  // Staff read how the field does on each problem, a contestant how they do.
  const canReadReport = useCanReadReport();
  const numbers = useProblemNumbers(contestId, canReadReport);
  const progress = useContestProgress(contestId);
  const showProgress = !canReadReport && !!progress?.size;
  // On a narrow screen the mark takes the arrow's place, so a long title
  // keeps its width.
  const arrowCell = showProgress && 'max-xl:hidden';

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
                  <tr className={TABLE_HEAD_ROW}>
                    {!hideLabels && (
                      <th className={cn(TABLE_HEAD_CELL, 'w-12')}>
                        {t('problems.label')}
                      </th>
                    )}
                    <th className={TABLE_HEAD_CELL}>
                      {t('problems.titleColumn')}
                    </th>
                    {numbers && (
                      <>
                        <th className={cn(TABLE_HEAD_CELL, 'w-px text-right')}>
                          {t('contests.numbers.tried')}
                        </th>
                        <th className={cn(TABLE_HEAD_CELL, 'w-px text-right')}>
                          {t('contests.numbers.solved')}
                        </th>
                      </>
                    )}
                    {showProgress && (
                      <th className={cn(TABLE_HEAD_CELL, 'w-px max-xl:pl-0')}>
                        <span className="max-xl:sr-only">
                          {t('contests.progress.title')}
                        </span>
                      </th>
                    )}
                    <th className={cn('w-10', arrowCell)} />
                  </tr>
                </thead>
                <tbody className="divide-y">
                  {problems.map((p) => {
                    const mark = progress?.get(p.problem_id);
                    return (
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
                        {numbers && (
                          <ProblemNumbers of={numbers.get(p.problem_id)} />
                        )}
                        {showProgress && (
                          <td className="whitespace-nowrap py-2 pr-3 xl:pl-3">
                            {mark && <ProblemProgressMark progress={mark} />}
                          </td>
                        )}
                        <td className={cn('px-2 py-2', arrowCell)}>
                          <ChevronRight className="h-4 w-4 text-muted-foreground group-hover:text-primary transition-colors" />
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </QueryView>
      )}
    </div>
  );
}

/** This many tried it with no solve: its tests or statement need a look. */
const UNSOLVED_AFTER = 5;

function ProblemNumbers({ of }: { of: ReportProblem | undefined }) {
  const { t } = useTranslation();
  const tried = of?.attempted_users ?? 0;
  const solved = of?.solved_users ?? 0;
  const suspect = solved === 0 && tried >= UNSOLVED_AFTER;
  return (
    <>
      <td className="px-3 py-2 text-right tabular-nums">{tried}</td>
      <td
        className={cn(
          'px-3 py-2 text-right tabular-nums',
          suspect && 'font-semibold text-amber-700 dark:text-amber-400',
        )}
        title={suspect ? t('contests.numbers.unsolved') : undefined}
      >
        {solved}
      </td>
    </>
  );
}

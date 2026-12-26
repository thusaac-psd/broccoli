import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, PaginatedList, toast } from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Loader2,
  Play,
  RotateCcw,
} from 'lucide-react';
import { useState } from 'react';

import { keys, useSimilarityApi } from '../api';
import { runError } from '../lib/format';
import { settled } from '../lib/settle';
import type { Overview, ProblemStatus } from '../types';
import { ReferenceStatus } from './ReferenceStatus';

/** Problems one page shows; contests rarely have more. */
const PROBLEMS_PER_PAGE = 20;

/** Starting checks, with which one is starting, shared by the bar and list. */
export function useStartRuns(contestId: number) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useSimilarityApi(contestId);
  const queryClient = useQueryClient();
  const [starting, setStarting] = useState<number | 'all' | null>(null);

  const start = async (problemId?: number) => {
    setStarting(problemId ?? 'all');
    try {
      const answer = await settled(
        api.startRuns(problemId == null ? undefined : [problemId]),
        t,
      );
      if (answer?.data.queued === 0) toast.info(t('dolos.run.already'));
      else toast.success(t('dolos.run.queued'));
    } catch (error) {
      toast.error(errorMessage(error, t('dolos.run.failed')));
    } finally {
      setStarting(null);
      void queryClient.invalidateQueries({
        queryKey: keys.all(contestId),
      });
    }
  };
  return { start, starting };
}

export type StartRuns = ReturnType<typeof useStartRuns>;

/** How checking works for this contest, and the button to check everything. */
export function CheckBar({
  overview,
  runs,
}: {
  overview: Overview;
  runs: StartRuns;
}) {
  const { t } = useTranslation();
  const anyChecked = overview.problems.some((p) => p.has_results);
  const anyPending = overview.problems.some((p) => p.pending);
  const toReview = overview.problems.reduce(
    (n, p) => n + p.flagged_unreviewed,
    0,
  );
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg border px-4 py-2.5">
      <p className="min-w-0 grow basis-80 text-xs text-muted-foreground">
        {overview.auto_check
          ? t('dolos.problems.autoOn')
          : t('dolos.problems.autoOff')}
      </p>
      {toReview > 0 && (
        <span className="inline-flex items-center gap-1 rounded-full bg-amber-500/15 px-2 py-0.5 text-xs font-medium text-amber-800 dark:text-amber-300">
          <AlertTriangle className="h-3 w-3" />
          {t('dolos.problems.toReview', { count: toReview })}
        </span>
      )}
      <Button
        size="sm"
        className="gap-1.5"
        disabled={runs.starting !== null || anyPending}
        onClick={() => runs.start()}
      >
        {runs.starting === 'all' || anyPending ? (
          <Loader2 className="h-4 w-4 animate-spin" />
        ) : anyChecked ? (
          <RotateCcw className="h-4 w-4" />
        ) : (
          <Play className="h-4 w-4" />
        )}
        {anyPending
          ? t('dolos.run.checking')
          : anyChecked
            ? t('dolos.run.recheckAll')
            : t('dolos.run.checkAll')}
      </Button>
    </div>
  );
}

/** Every problem's check, a page at a time, each with its own button. */
export function ProblemsList({
  overview,
  runs,
  onPickProblem,
}: {
  overview: Overview;
  runs: StartRuns;
  onPickProblem: (problemId: number) => void;
}) {
  return (
    <PaginatedList items={overview.problems} pageSize={PROBLEMS_PER_PAGE}>
      {(problems) => (
        <ul className="divide-y rounded-lg border">
          {problems.map((problem) => (
            <ProblemRow
              key={problem.problem_id}
              problem={problem}
              starting={runs.starting === problem.problem_id}
              disabled={runs.starting !== null}
              onStart={() => runs.start(problem.problem_id)}
              onPick={() => onPickProblem(problem.problem_id)}
            />
          ))}
        </ul>
      )}
    </PaginatedList>
  );
}

function ProblemRow({
  problem,
  starting,
  disabled,
  onStart,
  onPick,
}: {
  problem: ProblemStatus;
  starting: boolean;
  disabled: boolean;
  onStart: () => void;
  onPick: () => void;
}) {
  const { t } = useTranslation();
  const checked = problem.has_results;
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-1 px-4 py-1.5">
      <button
        type="button"
        onClick={onPick}
        disabled={!checked}
        title={checked ? t('dolos.problems.filterTo') : undefined}
        className="flex min-w-48 flex-1 items-center gap-3 text-left disabled:cursor-default"
      >
        <span className="inline-flex h-6 min-w-6 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold">
          {problem.label}
        </span>
        <span className="flex min-w-0 flex-wrap items-baseline gap-x-3">
          <span className="truncate text-sm font-medium">{problem.title}</span>
          <RunLine problem={problem} />
        </span>
      </button>
      {checked && (
        <span className="flex flex-wrap items-center gap-2 text-xs">
          {problem.outdated > 0 && !problem.pending && (
            <span
              className="text-amber-800 dark:text-amber-300"
              title={t('dolos.problems.outdatedHint')}
            >
              {t('dolos.problems.outdated', { count: problem.outdated })}
            </span>
          )}
          {problem.flagged_unreviewed > 0 ? (
            <span className="inline-flex items-center gap-1 rounded-full bg-amber-500/15 px-2 py-0.5 font-medium text-amber-800 dark:text-amber-300">
              <AlertTriangle className="h-3 w-3" />
              {t('dolos.problems.toReview', {
                count: problem.flagged_unreviewed,
              })}
            </span>
          ) : problem.flagged > 0 ? (
            <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 font-medium text-emerald-800 dark:text-emerald-300">
              <CheckCircle2 className="h-3 w-3" />
              {t('dolos.problems.allReviewed')}
            </span>
          ) : (
            <span className="text-muted-foreground">
              {t('dolos.problems.noneFlagged')}
            </span>
          )}
          {problem.flag_own && problem.flag_at != null && (
            <span className="text-muted-foreground">
              {t('dolos.problems.flagFrom', {
                percent: Math.round(problem.flag_at * 100),
              })}
            </span>
          )}
          {problem.confirmed > 0 && (
            <span className="rounded-full bg-red-500/15 px-2 py-0.5 font-medium text-red-800 dark:text-red-300">
              {t('dolos.problems.confirmed', { count: problem.confirmed })}
            </span>
          )}
        </span>
      )}
      <Button
        variant="ghost"
        size="sm"
        className="h-7 gap-1 text-xs"
        disabled={disabled || problem.pending}
        onClick={onStart}
        aria-label={t('dolos.run.checkProblem', { label: problem.label })}
      >
        {starting || problem.pending ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
        ) : checked ? (
          <RotateCcw className="h-3.5 w-3.5" />
        ) : (
          <Play className="h-3.5 w-3.5" />
        )}
        {checked ? t('dolos.run.recheck') : t('dolos.run.check')}
      </Button>
      <ReferenceStatus problems={[problem]} />
      {problem.run_status === 'failed' && problem.run_error && (
        <p className="w-full pl-10 text-xs text-destructive">
          {runError(t, problem.run_error)}
        </p>
      )}
    </li>
  );
}

function RunLine({ problem }: { problem: ProblemStatus }) {
  const { t } = useTranslation();
  const format = useFormat();
  if (problem.pending) {
    return (
      <span className="flex items-center gap-1 text-xs text-muted-foreground">
        <Clock className="h-3 w-3" />
        {t('dolos.run.inProgress')}
      </span>
    );
  }
  switch (problem.run_status) {
    case null:
    case 'queued':
    case 'running':
      return (
        <span className="text-xs text-muted-foreground">
          {t('dolos.run.never')}
        </span>
      );
    case 'failed':
      return (
        <span className="text-xs text-destructive">
          {t('dolos.run.lastFailed')}
        </span>
      );
    case 'done':
      return (
        <span className="text-xs text-muted-foreground">
          {t('dolos.run.summary', {
            submissions: problem.submissions ?? 0,
            pairs: problem.pairs ?? 0,
            when: problem.run_finished_at
              ? format.relative(problem.run_finished_at)
              : '',
          })}
        </span>
      );
    default:
      return problem.run_status satisfies never;
  }
}

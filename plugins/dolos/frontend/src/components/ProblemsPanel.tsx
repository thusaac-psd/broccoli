import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, toast } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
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
import { settled } from '../lib/settle';
import type { Overview, ProblemStatus } from '../types';

/** Every problem's check, with a button to check one or all of them. */
export function ProblemsPanel({
  contestId,
  overview,
  activeProblem,
  onPickProblem,
}: {
  contestId: number;
  overview: Overview;
  activeProblem?: number;
  onPickProblem: (problemId: number | undefined) => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useSimilarityApi(contestId);
  const queryClient = useQueryClient();
  const [starting, setStarting] = useState<number | 'all' | null>(null);

  const start = async (problemId?: number) => {
    setStarting(problemId ?? 'all');
    try {
      await settled(
        api.startRuns(problemId == null ? undefined : [problemId]),
        t,
      );
      toast.success(t('dolos.run.queued'));
    } catch (error) {
      toast.error(errorMessage(error, t('dolos.run.failed')));
    } finally {
      setStarting(null);
      void queryClient.invalidateQueries({
        queryKey: keys.overview(contestId),
      });
    }
  };

  const anyChecked = overview.problems.some((p) => p.run_status === 'done');
  const anyPending = overview.problems.some((p) => p.pending);

  return (
    <section className="rounded-lg border">
      <header className="flex flex-wrap items-center gap-3 border-b px-4 py-3">
        <div className="min-w-0 flex-1">
          <h2 className="text-sm font-semibold">{t('dolos.problems.title')}</h2>
          <p className="text-xs text-muted-foreground">
            {overview.auto_check
              ? overview.contest_ended
                ? t('dolos.problems.autoDone')
                : t('dolos.problems.autoPending')
              : t('dolos.problems.autoOff')}
          </p>
        </div>
        <Button
          size="sm"
          className="gap-1.5"
          disabled={starting !== null || anyPending}
          onClick={() => start()}
        >
          {starting === 'all' || anyPending ? (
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
      </header>
      <ul className="max-h-[26rem] divide-y overflow-y-auto">
        {overview.problems.map((problem) => (
          <ProblemRow
            key={problem.problem_id}
            problem={problem}
            active={activeProblem === problem.problem_id}
            starting={starting === problem.problem_id}
            disabled={starting !== null}
            onStart={() => start(problem.problem_id)}
            onPick={() =>
              onPickProblem(
                activeProblem === problem.problem_id
                  ? undefined
                  : problem.problem_id,
              )
            }
          />
        ))}
      </ul>
    </section>
  );
}

function ProblemRow({
  problem,
  active,
  starting,
  disabled,
  onStart,
  onPick,
}: {
  problem: ProblemStatus;
  active: boolean;
  starting: boolean;
  disabled: boolean;
  onStart: () => void;
  onPick: () => void;
}) {
  const { t } = useTranslation();
  const checked = problem.run_status === 'done';
  return (
    <li
      className={cn(
        'flex flex-wrap items-center gap-x-4 gap-y-1 px-4 py-2.5',
        active && 'bg-primary/5',
      )}
    >
      <button
        type="button"
        onClick={onPick}
        disabled={!checked}
        aria-pressed={active}
        title={checked ? t('dolos.problems.filterTo') : undefined}
        className="flex min-w-0 flex-1 items-center gap-3 text-left disabled:cursor-default"
      >
        <span className="inline-flex h-7 min-w-7 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold">
          {problem.label}
        </span>
        <span className="min-w-0">
          <span className="block truncate text-sm font-medium">
            {problem.title}
          </span>
          <RunLine problem={problem} />
        </span>
      </button>
      {checked && (
        <span className="flex items-center gap-2 text-xs">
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
      {problem.run_status === 'failed' && problem.run_error && (
        <p className="w-full pl-10 text-xs text-destructive">
          {problem.run_error}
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

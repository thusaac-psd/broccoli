import type { SubmissionEntry } from '../features/submission/hooks/submission-entries.ts';

/** One custom test case. Its `id` stays its own as others come and go. */
export interface CustomCase {
  id: number;
  input: string;
  expectedOutput: string;
}

/**
 * The custom test cases of one problem page, kept by the page so that they
 * outlive the editor while the statement is on screen.
 */
export interface CustomRun {
  cases: CustomCase[];
  activeId: number;
  /** The cases the latest run was sent with, in the order it numbers them. */
  sent: CustomCase[];
  /** Whether the panel is open. */
  open: boolean;
}

export const NEW_CUSTOM_RUN: CustomRun = {
  cases: [{ id: 1, input: '', expectedOutput: '' }],
  activeId: 1,
  sent: [],
  open: false,
};

export function addCase(run: CustomRun): CustomRun {
  // Never the id of a removed case the latest run still holds a result for.
  const id = Math.max(...[...run.cases, ...run.sent].map((tc) => tc.id)) + 1;
  return {
    ...run,
    cases: [...run.cases, { id, input: '', expectedOutput: '' }],
    activeId: id,
  };
}

export function removeCase(run: CustomRun, id: number): CustomRun {
  const index = run.cases.findIndex((tc) => tc.id === id);
  if (index < 0 || run.cases.length <= 1) return run;
  const cases = run.cases.filter((tc) => tc.id !== id);
  return {
    ...run,
    cases,
    activeId:
      run.activeId === id
        ? cases[Math.min(index, cases.length - 1)].id
        : run.activeId,
  };
}

export function editCase(
  run: CustomRun,
  id: number,
  change: Partial<Omit<CustomCase, 'id'>>,
): CustomRun {
  return {
    ...run,
    cases: run.cases.map((tc) => (tc.id === id ? { ...tc, ...change } : tc)),
  };
}

type RunResult = NonNullable<
  NonNullable<SubmissionEntry['codeRun']>['result']
>['test_case_results'][number];

/** What the panel shows of the latest run, for the case on screen. */
export interface RunView {
  /** How much of a run still going is done; none once it ended. */
  running: { done: number; total: number } | null;
  /** How the run as a whole failed, in place of a case's result. */
  failure: 'refused' | 'compilationError' | 'systemError' | null;
  result: RunResult | null;
  /** The case was edited after the run took it. */
  outdated: boolean;
}

/** Whether a run is on its way to the server or being judged. */
export function runInFlight(latest: SubmissionEntry | null): boolean {
  return latest?.status === 'submitting' || latest?.status === 'polling';
}

export function runView(
  run: CustomRun,
  latest: SubmissionEntry | null,
): RunView | null {
  if (!latest) return null;
  const codeRun = latest.codeRun;
  const results = codeRun?.result?.test_case_results ?? [];
  const index = run.sent.findIndex((tc) => tc.id === run.activeId);
  const result = results.find((r) => r.run_index === index) ?? null;
  const shown = run.cases.find((tc) => tc.id === run.activeId);
  const sent = run.sent[index];
  const ended = latest.status === 'done';
  let failure: RunView['failure'] = null;
  if (latest.status === 'rejected' || latest.status === 'error') {
    failure = 'refused';
  } else if (ended && codeRun?.status === 'CompilationError') {
    failure = 'compilationError';
  } else if (
    ended &&
    codeRun?.status === 'SystemError' &&
    results.length === 0
  ) {
    failure = 'systemError';
  }
  return {
    running: runInFlight(latest)
      ? { done: results.length, total: run.sent.length }
      : null,
    failure,
    result: failure ? null : result,
    outdated:
      result !== null &&
      (sent.input !== shown?.input ||
        sent.expectedOutput !== shown?.expectedOutput),
  };
}

/**
 * Whether a case's verdict says something without an expected output: how the
 * program ended does, whether its output is right does not.
 */
export function verdictTells(verdict: string, hasExpected: boolean): boolean {
  return hasExpected || (verdict !== 'Accepted' && verdict !== 'WrongAnswer');
}

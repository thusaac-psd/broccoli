import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { SubmissionEntry } from '../features/submission/hooks/submission-entries.ts';
import {
  addCase,
  type CustomRun,
  editCase,
  NEW_CUSTOM_RUN,
  removeCase,
  runInFlight,
  runView,
  verdictTells,
} from './custom-run.ts';

const threeCases = (): CustomRun => {
  let run = editCase(NEW_CUSTOM_RUN, 1, { input: 'one' });
  run = editCase(addCase(run), 2, { input: 'two' });
  run = editCase(addCase(run), 3, { input: 'three' });
  return { ...run, activeId: 1, sent: run.cases };
};

/** A run in `status` whose cases in `done` have results, named by index. */
function entry(
  status: SubmissionEntry['status'],
  runStatus: string,
  done: number[] = [],
): SubmissionEntry {
  return {
    id: 1,
    submission: null,
    status,
    error: null,
    isRun: true,
    codeRun: {
      status: runStatus,
      result: {
        test_case_results: done.map((run_index) => ({
          run_index,
          stdout: `out ${run_index}`,
        })),
      },
    } as unknown as SubmissionEntry['codeRun'],
  };
}

test('a result stays with its case when another is removed', () => {
  const run = removeCase(threeCases(), 1);
  assert.equal(run.activeId, 2);
  const view = runView(run, entry('done', 'Judged', [0, 1, 2]));
  assert.equal(view?.result?.stdout, 'out 1');
  assert.equal(view?.outdated, false);
});

test('a new case never takes the result of a removed one', () => {
  const run = addCase(removeCase(threeCases(), 3));
  assert.equal(runView(run, entry('done', 'Judged', [0, 1, 2]))?.result, null);
});

test('the result of a case edited since is outdated', () => {
  const run = editCase(threeCases(), 1, { input: 'changed' });
  assert.equal(
    runView(run, entry('done', 'Judged', [0, 1, 2]))?.outdated,
    true,
  );
});

test('a run with cases left is running and shows the finished ones', () => {
  const latest = entry('polling', 'Running', [0]);
  assert.equal(runInFlight(latest), true);
  const view = runView(threeCases(), latest);
  assert.deepEqual(view?.running, { done: 1, total: 3 });
  assert.equal(view?.result?.stdout, 'out 0');
});

test('a run that failed as a whole says how', () => {
  const run = threeCases();
  assert.equal(
    runView(run, entry('done', 'SystemError'))?.failure,
    'systemError',
  );
  assert.equal(
    runView(run, entry('done', 'CompilationError', [0]))?.failure,
    'compilationError',
  );
  assert.equal(runView(run, entry('rejected', 'Queued'))?.failure, 'refused');
});

test('without an expected output only a crash or a limit is a verdict', () => {
  assert.equal(verdictTells('Accepted', false), false);
  assert.equal(verdictTells('WrongAnswer', false), false);
  assert.equal(verdictTells('RuntimeError', false), true);
  assert.equal(verdictTells('WrongAnswer', true), true);
});

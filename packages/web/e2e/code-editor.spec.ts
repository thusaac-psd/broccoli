import { expect, type Page, test } from '@playwright/test';

import {
  CONTEST_TYPE,
  cursorPage,
  mockApi,
  NOW,
  opened,
  runClockUntil,
  submission,
} from './api';
import registries from './fixture-registries.json' with { type: 'json' };

// Writing, running and submitting code on a problem page: what is on screen
// is what is judged, and what the judge says of it stays in view.

const CODING = '/contests/1/problems/1?tab=coding';
const submit = (page: Page) =>
  page.getByRole('button', { name: 'Submit', exact: true });
const run = (page: Page) =>
  page.getByRole('button', { name: 'Run', exact: true });
const tab = (page: Page, name: string) =>
  page.getByRole('button', { name, exact: true });

const source = (name: string, content: string | Buffer = `// ${name}`) => ({
  name,
  mimeType: 'text/plain',
  buffer: Buffer.from(content),
});

const upload = (page: Page, ...files: ReturnType<typeof source>[]) =>
  page.locator('input[type=file]').setInputFiles(files);

/** The names of the files each submission carried, as they are sent. */
async function recordSubmits(page: Page): Promise<string[][]> {
  const sent: string[][] = [];
  await page.route(
    /\/api\/v1\/contests\/1\/problems\/1\/submissions$/,
    (route) => {
      const { files } = route.request().postDataJSON() as {
        files: { filename: string }[];
      };
      sent.push(files.map((file) => file.filename));
      return route.fulfill({
        status: 201,
        json: {
          ...judged(9),
          files: [],
          result: null,
          status: 'Queued',
        },
      });
    },
  );
  await page.route(/\/api\/v1\/submissions\/9$/, (route) =>
    route.fulfill({ json: judged(9) }),
  );
  return sent;
}

/** Submission `id` as its own page reads it, judged wrong. */
const judged = (id: number) => ({
  ...opened(submission(id, 2, 'WrongAnswer')),
  created_at: new Date(NOW).toISOString(),
  files: [{ filename: 'solution.cpp', content: 'int main() {}' }],
  result: {
    judgement_id: id,
    verdict: 'WrongAnswer',
    score: 40,
    time_used: 12,
    memory_used: 2048,
    judged_at: new Date(NOW).toISOString(),
    test_case_results: [],
    test_case_pagination: null,
  },
});

test('a second uploaded source replaces the one on screen, and undo brings it back', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  const sent = await recordSubmits(page);
  await page.goto(CODING);
  await expect(submit(page)).toBeEnabled();
  await upload(page, source('a.cpp'));
  await expect(tab(page, 'a.cpp')).toBeVisible();

  await upload(page, source('a2.cpp'));
  await expect(tab(page, 'a2.cpp')).toBeVisible();
  await expect(tab(page, 'a.cpp')).toHaveCount(0);
  await expect(page.getByText('Replaced a.cpp with a2.cpp')).toBeVisible();

  await submit(page).click();
  await expect.poll(() => sent).toEqual([['a2.cpp']]);

  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(tab(page, 'a.cpp')).toBeVisible();
  await expect(tab(page, 'a2.cpp')).toHaveCount(0);
});

test('several source files are sent only once the contestant agrees to it', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  const sent = await recordSubmits(page);
  await page.goto(CODING);
  await expect(submit(page)).toBeEnabled();
  await upload(page, source('a.cpp'), source('b.cpp'), source('c.h'));

  await submit(page).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Send 2 source files?');
  await expect(dialog).toContainText('a.cpp and b.cpp');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toBeHidden();
  expect(sent).toEqual([]);

  await submit(page).click();
  await dialog.getByRole('button', { name: 'Submit' }).click();
  await expect.poll(() => sent).toEqual([['a.cpp', 'b.cpp', 'c.h']]);
});

test('an empty file, and code over the limit, are explained before sending', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await page.route('**/api/v1/plugins/registries', (route) =>
    route.fulfill({ json: { ...registries, code_max_bytes: 1024 * 1024 } }),
  );
  const sent = await recordSubmits(page);
  await page.goto(CODING);
  await expect(submit(page)).toBeEnabled();
  await page.getByRole('button', { name: 'Add file' }).click();
  await submit(page).click();
  await expect(page.getByText('file1.c is empty.')).toBeVisible();

  await page.getByRole('button', { name: 'Close file1.c' }).click();
  await upload(page, source('big.cpp', 'x'.repeat(1024 * 1024 + 1)));
  await submit(page).click();
  await expect(
    page.getByText('Your code is over the 1.0 MB limit.'),
  ).toBeVisible();
  expect(sent).toEqual([]);
});

test('a GBK source file is read as text, and says so', async ({ page }) => {
  await mockApi(page, 'contestant');
  await page.goto(CODING);
  await expect(submit(page)).toBeEnabled();
  // "中文" in GBK.
  await upload(
    page,
    source('gbk.cpp', Buffer.from([0x2f, 0x2f, 0xd6, 0xd0, 0xce, 0xc4])),
  );
  await expect(page.getByText(/read as GBK: gbk\.cpp/)).toBeVisible();
  await expect(page.locator('.view-lines')).toContainText('//中文');
});

test('Submit stays held for a moment once a submission is accepted', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  const sent = await recordSubmits(page);
  await page.goto(CODING);
  await expect(submit(page)).toBeEnabled();
  await page.clock.pauseAt(NOW + 3_600_000);
  await submit(page).click();
  await expect(page.getByText('#9')).toBeVisible();
  await expect(submit(page)).toBeDisabled();
  await page.clock.runFor(1_500);
  await expect(submit(page)).toBeEnabled();
  expect(sent).toHaveLength(1);
});

/** A test run of two cases, `done` of them finished. */
const codeRun = (status: string, done: number) => ({
  id: 7,
  contest_id: 1,
  contest_type: CONTEST_TYPE,
  problem_id: 1,
  problem_title: 'Sum of Two Integers',
  user_id: 2,
  username: 'alice',
  language: 'cpp',
  status,
  created_at: new Date(NOW).toISOString(),
  files: [],
  custom_test_cases: [{ input: 'one' }, { input: 'two' }],
  result:
    status === 'Queued'
      ? null
      : {
          test_case_results: Array.from({ length: done }, (_, run_index) => ({
            id: run_index + 1,
            run_index,
            verdict: run_index === 0 ? 'RuntimeError' : 'Accepted',
            score: 0,
            stdout: `out ${run_index + 1}`,
          })),
        },
});

/** Starts a run of the cases `one` and `two`, answered by `polled`. */
async function runTwoCases(page: Page, polled: () => unknown) {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  await page.route(/\/api\/v1\/contests\/1\/problems\/1\/code-runs$/, (route) =>
    route.fulfill({ status: 201, json: codeRun('Queued', 0) }),
  );
  await page.route(/\/api\/v1\/code-runs\/7$/, (route) =>
    route.fulfill({ json: polled() }),
  );
  await page.goto(CODING);
  await run(page).click();
  const stdin = page.getByLabel('stdin');
  await stdin.fill('one');
  await page.getByRole('button', { name: 'Add test case' }).click();
  await stdin.fill('two');
  await page.getByRole('button', { name: 'Case 1', exact: true }).click();
  await run(page).click();
}

test('a run shows each case as it finishes, and a crash with no expected output', async ({
  page,
}) => {
  let answer = codeRun('Running', 1);
  await runTwoCases(page, () => answer);
  await expect(page.getByText('Running... 1 of 2 done')).toBeVisible();
  await expect(page.getByText('Runtime Error')).toBeVisible();
  await expect(page.getByText('out 1')).toBeVisible();
  await expect(run(page)).toBeDisabled();

  answer = codeRun('Judged', 2);
  await runClockUntil(page, () => expect(run(page)).toBeEnabled(), {
    stepMs: 1_000,
  });

  // The input and its result are still there after a look at the statement.
  await page.getByRole('button', { name: 'Description', exact: true }).click();
  await submit(page).click();
  await expect(page.getByLabel('stdin')).toHaveValue('one');
  await expect(page.getByText('out 1')).toBeVisible();

  // Each result stays with its case.
  await page.getByRole('button', { name: 'Remove case 1' }).click();
  await expect(page.getByLabel('stdin')).toHaveValue('two');
  await expect(page.getByText('out 2')).toBeVisible();
  await expect(page.getByText('Executed')).toBeVisible();
  await page.getByLabel('stdin').fill('other');
  await expect(page.getByText('Case edited since this run')).toBeVisible();
});

test('a run the judge failed to run says so', async ({ page }) => {
  await runTwoCases(page, () => codeRun('SystemError', 0));
  await expect(page.getByText(/The judge failed to run this/)).toBeVisible();
});

test('a run that failed for a known cause names it over its finished cases', async ({
  page,
}) => {
  await runTwoCases(page, () => {
    const failed = codeRun('SystemError', 1);
    return {
      ...failed,
      result: { ...failed.result, error_code: 'OPERATION_LOST' },
    };
  });
  await expect(page.getByText(/judging step was lost/)).toBeVisible();
  await expect(page.getByText('out 1')).toBeVisible();
});

test('fullscreen shows the latest result beside Submit', async ({ page }) => {
  await mockApi(page, 'contestant');
  await recordSubmits(page);
  await page.goto(CODING);
  await page.getByRole('button', { name: 'Toggle fullscreen' }).click();
  await submit(page).click();
  await expect(page.getByRole('status')).toHaveText(/Wrong Answer/);
});

test('an open row of the submissions list follows its judging', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let done = false;
  const running = {
    ...submission(9, 2, 'WrongAnswer'),
    status: 'Queued',
    verdict: null,
    score: null,
  };
  await page.route(/\/api\/v1\/contests\/1\/submissions(\?|$)/, (route) =>
    route.fulfill({
      json: cursorPage([
        done ? { ...submission(9, 2, 'WrongAnswer'), score: 40 } : running,
      ]),
    }),
  );
  await page.route(/\/api\/v1\/submissions\/9$/, (route) =>
    route.fulfill({
      json: done ? judged(9) : { ...judged(9), status: 'Queued', result: null },
    }),
  );
  await page.goto('/contests/1/submissions');
  await page.getByRole('row', { name: /#9/ }).click();
  await expect(page.getByText('Waiting for a judge')).toBeVisible();

  done = true;
  await runClockUntil(
    page,
    () =>
      expect(page.getByRole('button', { name: 'Source code' })).toBeVisible(),
    { stepMs: 1_000 },
  );
  await expect(page.getByRole('columnheader', { name: 'Score' })).toBeVisible();
  await runClockUntil(
    page,
    () =>
      expect(page.getByRole('cell', { name: '40', exact: true })).toBeVisible(),
    { stepMs: 5_000 },
  );
  await expect(page.getByRole('button', { name: 'Copy' })).toBeVisible();
});

import { expect, test } from '@playwright/test';

import {
  CONTEST_TYPE,
  cursorPage,
  judgement,
  mockApi,
  NOW,
  opened,
  openFilters,
  problem,
  submission,
  SYSTEM_ERROR_DETAIL,
} from './api';
import registries from './fixture-registries.json' with { type: 'json' };

test('a contest submission names its author by name and username, with no ids', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.goto('/contests/1/submissions');
  const author = page.getByRole('cell', { name: /Alice/ }).first();
  await expect(author).toHaveText('Alicealice');
  await expect(page.getByText(/contest #/)).toHaveCount(0);
});

test('a long problem title stays on one line on a phone, in full in its title', async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mockApi(page, 'admin');
  await page.goto('/contests/1/submissions');
  const title = page
    .getByText('Shortest Path on a Very Long Named Grid Problem')
    .first();
  await expect(title).toHaveAttribute(
    'title',
    'Shortest Path on a Very Long Named Grid Problem',
  );
  const { height, lineHeight } = await title.evaluate((element) => ({
    height: element.getBoundingClientRect().height,
    lineHeight: parseFloat(getComputedStyle(element).lineHeight),
  }));
  expect(height).toBeLessThanOrEqual(lineHeight + 1);
});

// Staff narrow a contest's submissions to one user they pick by name, as
// every submission's list does; anyone finds a peer's by name in the search.
test('staff narrow a contest submissions list to a user they pick by name', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const listed: URL[] = [];
  await page.route(/\/api\/v1\/contests\/1\/submissions\?/, (route) => {
    listed.push(new URL(route.request().url()));
    return route.fulfill({
      json: cursorPage([submission(2, 2, 'WrongAnswer')]),
    });
  });
  await page.goto('/contests/1/submissions');
  await openFilters(page);
  await page.getByRole('button', { name: 'User' }).click();
  await page
    .getByRole('combobox', { name: 'Search by username, name or ID' })
    .fill('ali');
  await page.getByRole('option', { name: /alice/ }).click();

  await expect(page).toHaveURL(/user=2/);
  await expect.poll(() => listed.at(-1)?.searchParams.get('user_id')).toBe('2');
  await page.getByRole('button', { name: 'Clear filters' }).click();
  await expect(page).not.toHaveURL(/user=/);
});

test('a contestant finds a contest submission by text, with no user picker', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  const listed: URL[] = [];
  await page.route(/\/api\/v1\/contests\/1\/submissions\?/, (route) => {
    listed.push(new URL(route.request().url()));
    return route.fulfill({
      json: cursorPage([submission(2, 2, 'WrongAnswer')]),
    });
  });
  await page.goto('/contests/1/submissions');
  await expect(page.getByRole('button', { name: 'User' })).toHaveCount(0);
  const search = page.getByRole('searchbox', {
    name: 'Search by user or problem…',
  });
  await search.fill('Alice');
  await search.press('Enter');

  await expect(page).toHaveURL(/q=Alice/);
  await expect.poll(() => listed.at(-1)?.searchParams.get('q')).toBe('Alice');
});

const DISABLED_OUTAGE = { state: 'disabled', plugin_id: 'alpha-rules' };
/** What the server says closes work while `alpha-rules` is disabled. */
const CLOSED_BY_CONTEST_TYPE = {
  plugin_id: 'alpha-rules',
  provides: 'contest_type',
  reason: 'disabled',
};
const WAITING = 'Waiting: contest plugin alpha-rules is disabled';

/** A submission parked because its contest type's provider is disabled. */
const parked = (id: number) => ({
  ...submission(id, 2, 'Accepted'),
  status: 'Queued',
  verdict: null,
  score: null,
  time_used: null,
  memory_used: null,
  parked_by: CLOSED_BY_CONTEST_TYPE,
});

test('a submission parked while its contest plugin is disabled says it is waiting, not queued', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await page.route(/\/api\/v1\/contests\/1\/submissions(\?|$)/, (route) =>
    route.fulfill({ json: cursorPage([parked(6)]) }),
  );
  await page.goto('/contests/1/submissions');
  await expect(page.getByText(WAITING)).toBeVisible();
  await expect(page.getByText('Queued', { exact: true })).toHaveCount(0);
});

test('a parked submission says it is waiting and is asked for ever more slowly', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let polls = 0;
  await page.route(/\/api\/v1\/submissions\/6(\?|$)/, (route) => {
    polls += 1;
    return route.fulfill({
      json: { ...opened(parked(6)), files: [], result: null },
    });
  });
  await page.route('**/api/v1/submissions/6/judgements', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/submissions/6');
  await expect(page.getByText(WAITING)).toBeVisible();

  await page.clock.runFor(120_000);
  await expect(page.getByText(WAITING)).toBeVisible();
  // At its usual second apart, two minutes would have been 120 polls.
  expect(polls).toBeLessThan(15);
});

test('a parked submission shows one consistent status: waiting, with nothing in progress or spinning', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await page.route(/\/api\/v1\/submissions\/6(\?|$)/, (route) =>
    route.fulfill({ json: { ...opened(parked(6)), files: [], result: null } }),
  );
  await page.route('**/api/v1/submissions/6/judgements', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/submissions/6');
  await expect(page.getByText(WAITING)).toBeVisible();
  await expect(page.getByText('In progress', { exact: true })).toHaveCount(0);
  await expect(page.getByText('Judging...')).toHaveCount(0);
  await expect(page.locator('.animate-spin')).toHaveCount(0);
});

test('a parked judgement in the history says what it waits for, as its submission does', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route(/\/api\/v1\/submissions\/6(\?|$)/, (route) =>
    route.fulfill({ json: { ...opened(parked(6)), files: [], result: null } }),
  );
  const waiting = {
    id: 61,
    submission_id: 6,
    version: 2,
    is_current: true,
    is_finalized: false,
    status: 'Queued',
    verdict: null,
    score: null,
    time_used: null,
    memory_used: null,
    compile_output: null,
    error_code: null,
    error_message: null,
    judge_epoch: 2,
    target_worker_id: null,
    created_at: new Date(NOW).toISOString(),
    finalized_at: null,
    test_case_results: [],
    test_case_pagination: null,
    withheld: null,
    case_changes: null,
    config_issues: false,
    judged_on_earlier_inputs: false,
    parked_by: CLOSED_BY_CONTEST_TYPE,
  };
  await page.route('**/api/v1/submissions/6/judgements', (route) =>
    route.fulfill({
      json: [{ ...waiting, id: 60, version: 1, is_current: false }, waiting],
    }),
  );
  await page.goto('/submissions/6');
  const history = page.getByText('v2').locator('xpath=ancestor::div[2]');
  await expect(history.getByText(WAITING)).toBeVisible();
  await expect(history.getByText('Queued', { exact: true })).toHaveCount(0);
});

test('a problem whose practice contest type has no provider offers no submit', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await page.route(/\/api\/v1\/problems\/1(\?|$)/, (route) =>
    route.fulfill({
      json: {
        ...problem(1),
        plugin_outage: DISABLED_OUTAGE,
        closed_by: CLOSED_BY_CONTEST_TYPE,
      },
    }),
  );
  await page.goto('/problems/1?tab=coding');
  await expect(
    page.getByText(
      'Submissions paused: contest plugin alpha-rules is disabled.',
    ),
  ).toBeVisible();
  await expect(page.getByRole('button', { name: 'Submit' })).toHaveCount(0);
});

const JUDGED_WITH_ISSUES = "Judged while this problem's settings had issues";

/** The current judgement of submission 1 (problem 2), with its issue flag. */
async function judgementOne(
  page: import('@playwright/test').Page,
  configIssues: boolean | null,
) {
  await page.route('**/api/v1/submissions/1/judgements/1?**', (route) =>
    route.fulfill({
      json: { ...judgement(1, 1), config_issues: configIssues },
    }),
  );
}

test('staff see that a judgement ran while its problem had config issues, with the issues as they stand', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await judgementOne(page, true);
  await page.route('**/api/v1/problems/2/config/issues', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'beta-rules',
          scope: 'problem',
          ref_id: '2',
          contest_id: null,
          problem_id: 2,
          label: null,
          namespace: 'task',
          errors: [
            {
              path: 'subtasks[0].test_cases[0]',
              message: "this problem has no test case 't2'",
              kind: 'plugin',
              key: null,
              params: {},
            },
          ],
        },
      ],
    }),
  );
  await page.goto('/submissions/1');
  const notice = page
    .getByRole('alert')
    .filter({ hasText: JUDGED_WITH_ISSUES });
  await expect(notice).toBeVisible();
  await expect(notice).toContainText('beta-rules › task on this problem');
});

test('the notice says a rejudge scores the submission once its problem has no config issues', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await judgementOne(page, true);
  await page.route('**/api/v1/problems/2/config/issues', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/submissions/1');
  const notice = page
    .getByRole('alert')
    .filter({ hasText: JUDGED_WITH_ISSUES });
  await expect(notice).toContainText('Rejudge to score this submission');
});

test('a judgement whose problem had no config issues shows no notice', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await judgementOne(page, false);
  await page.goto('/submissions/1');
  await expect(
    page.getByRole('heading', { name: 'Submission #1', exact: true }),
  ).toBeVisible();
  await expect(page.getByText(JUDGED_WITH_ISSUES)).toHaveCount(0);
});

test("staff see in the Versions card that a version was applied after its problem's inputs changed", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const version = (id: number, earlier: boolean) => ({
    id,
    submission_id: 1,
    version: id,
    is_current: id === 2,
    is_finalized: true,
    status: 'Judged',
    verdict: 'Accepted',
    score: 100,
    judge_epoch: id,
    created_at: '2025-10-01T14:30:00Z',
    test_case_results: [],
    judged_on_earlier_inputs: earlier,
  });
  await page.route('**/api/v1/submissions/1/judgements', (route) =>
    route.fulfill({ json: [version(1, false), version(2, true)] }),
  );
  await page.goto('/submissions/1');
  const badges = page.getByText('Judged on earlier inputs', { exact: true });
  await expect(badges).toHaveCount(1);
  await expect(badges).toHaveAttribute(
    'title',
    /test data, limits, checker or other files changed/,
  );
});

test('staff see a system error once, its cause in their language and the server message as detail', async ({
  page,
}) => {
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  await mockApi(page, 'admin');
  await page.goto('/submissions/5');
  await expect(page.getByText('系统消息', { exact: true })).toHaveCount(1);
  await expect(page.getByText(/队列/).first()).toBeVisible();
  await expect(page.getByText('服务器提供的详细信息')).toBeVisible();
  await expect(
    page.getByText('sandbox: cgroup memory controller unavailable'),
  ).toBeVisible();
});

for (const status of ['Running', 'Judged'] as const) {
  test(`a ${status.toLowerCase()} submission whose test case rows are withheld says so in one line`, async ({
    page,
  }) => {
    await mockApi(page, 'contestant');
    const result = {
      ...SYSTEM_ERROR_DETAIL.result,
      verdict: status === 'Judged' ? 'WrongAnswer' : null,
      error_code: null,
      error_message: null,
      judgement_id: 9,
      test_case_results: [],
      test_case_pagination: null,
    };
    await page.route(/\/api\/v1\/submissions\/9(\?|$)/, (route) =>
      route.fulfill({
        json: { ...SYSTEM_ERROR_DETAIL, id: 9, status, result },
      }),
    );
    await page.route(/\/api\/v1\/submissions\/9\/judgements$/, (route) =>
      route.fulfill({ json: [] }),
    );
    await page.goto('/submissions/9');
    await expect(page.getByText('Per-test results hidden')).toBeVisible();
    await expect(page.getByText('No test results available')).toHaveCount(0);
  });
}

test('a compilation error shows its compiler output once, and no test cases', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const result = {
    ...SYSTEM_ERROR_DETAIL.result,
    verdict: 'CompilationError',
    compile_output: './solution.c:1:10: fatal error: algorithm: No such file',
    error_code: null,
    error_message: null,
    judgement_id: 9,
    test_case_results: [1, 2, 3].map((n) => ({
      id: n,
      test_case_id: n,
      verdict: 'Skipped',
      score: 0,
      time_used: null,
      memory_used: null,
    })),
    test_case_pagination: { page: 1, per_page: 20, total: 3, total_pages: 1 },
  };
  await page.route(/\/api\/v1\/submissions\/9(\?|$)/, (route) =>
    route.fulfill({
      json: {
        ...SYSTEM_ERROR_DETAIL,
        id: 9,
        status: 'CompilationError',
        result,
      },
    }),
  );
  await page.route(/\/api\/v1\/submissions\/9\/judgements\/9/, (route) =>
    route.fulfill({
      json: {
        ...judgement(9, 9),
        test_case_results: result.test_case_results,
        test_case_pagination: result.test_case_pagination,
      },
    }),
  );
  await page.route(/\/api\/v1\/submissions\/9\/judgements$/, (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/submissions/9');
  await expect(page.getByText(/fatal error: algorithm/)).toBeVisible();
  await expect(page.getByText('Compile output', { exact: true })).toHaveCount(
    1,
  );
  await expect(page.getByText(/Test Case #/)).toHaveCount(0);
});

test("a contest problem's recent submissions link to the viewer's own submissions to it, with everyone's one click away", async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  const lists: URLSearchParams[] = [];
  page.on('request', (request) => {
    const url = new URL(request.url());
    if (url.pathname === '/api/v1/contests/1/submissions') {
      lists.push(url.searchParams);
    }
  });
  await page.goto('/contests/1/problems/1?tab=coding');
  const all = page.getByRole('link', { name: 'View all submissions' });
  await expect(all).toHaveAttribute(
    'href',
    '/contests/1/submissions?problem=1&user=2',
  );
  lists.length = 0;
  await all.click();
  await expect(page).toHaveURL(/\/contests\/1\/submissions\?problem=1&user=2$/);
  await expect
    .poll(() =>
      lists.some(
        (q) => q.get('problem_id') === '1' && q.get('user_id') === '2',
      ),
    )
    .toBe(true);

  // Everyone's submissions to the problem are one click away.
  lists.length = 0;
  await page.getByRole('button', { name: 'My submissions' }).click();
  await expect(page).toHaveURL(/\/contests\/1\/submissions\?problem=1$/);
  await expect
    .poll(() =>
      lists.some((q) => q.get('problem_id') === '1' && !q.has('user_id')),
    )
    .toBe(true);
});

test('a submission shows its score with its unit, apart', async ({ page }) => {
  await mockApi(page, 'contestant');
  await page.goto('/submissions/1');
  await expect(page.getByText('100 pts', { exact: true })).toBeVisible();
});

test('a submission of a pass-or-fail contest type shows its verdict and no score', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await page.route('**/api/v1/plugins/registries', (route) =>
    route.fulfill({
      json: {
        ...registries,
        contest_type_handlers: registries.contest_type_handlers.map(
          (handler) =>
            handler.contest_type === CONTEST_TYPE
              ? { ...handler, pass_fail: true }
              : handler,
        ),
      },
    }),
  );
  await page.goto('/submissions/1');
  await expect(page.getByText('Accepted').first()).toBeVisible();
  await expect(page.getByText(/\bpts\b/)).toHaveCount(0);
});

test('a submission of a contest type no plugin registers now shows no score', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  // Its plugin is unloaded: the type may be pass or fail, so a score shown
  // now could say nothing.
  await page.route('**/api/v1/plugins/registries', (route) =>
    route.fulfill({
      json: {
        ...registries,
        contest_type_handlers: registries.contest_type_handlers.filter(
          (handler) => handler.contest_type !== CONTEST_TYPE,
        ),
      },
    }),
  );
  await page.goto('/submissions/1');
  await expect(page.getByText('Accepted').first()).toBeVisible();
  await expect(page.getByText(/\bpts\b/)).toHaveCount(0);
});

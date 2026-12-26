import {
  cursorPage,
  expect,
  judgement,
  mockApi,
  NOW,
  opened,
  type Page,
  problem,
  runClockUntil,
  RUNNING,
  submission,
  SYSTEM_ERROR_DETAIL,
  test,
} from '../../../../packages/web/e2e/api';
import { AxeBuilder } from '../../../../packages/web/e2e/page-check';
import type {
  ContestInfo,
  SubtaskScores,
  TaskInfo,
  TokensLeft,
  TokenStatus,
} from '../src/contract.gen';

test('an IOI submission that failed to judge shows the server message once, as the host labels it', async ({
  page,
}) => {
  await mockApi(page, 'contestant', { plugins: ['ioi'], contestType: 'ioi' });
  await page.route(
    '**/api/v1/p/ioi/api/plugins/ioi/contests/1/problems/3/config',
    (route) =>
      route.fulfill({
        json: {
          scoring_mode: 'sum_best_subtask',
          feedback_level: 'none',
          max_score: 0,
          subtasks: [],
        } satisfies TaskInfo,
      }),
  );
  await page.route('**/api/v1/p/ioi/api/plugins/ioi/contests/1/info', (route) =>
    route.fulfill({
      json: {
        scoring_mode: 'sum_best_subtask',
        feedback_level: 'none',
        scoreboard_visibility: 'all_contest_viewers',
        scoreboard_tiebreaker: 'equal_rank',
        token_mode: 'none',
      } satisfies ContestInfo,
    }),
  );
  await page.route(/\/api\/v1\/submissions\/5$/, (route) =>
    route.fulfill({
      json: { ...SYSTEM_ERROR_DETAIL, contest_id: 1, contest_type: 'ioi' },
    }),
  );
  await page.goto('/contests/1/submissions/5');
  await expect(
    page.getByText('Results are not visible for this contest.'),
  ).toBeVisible();
  await expect(page.getByText('System message', { exact: true })).toHaveCount(
    1,
  );
  await expect(page.getByText('Details from the server')).toBeVisible();
  await expect(
    page.getByText('sandbox: cgroup memory controller unavailable'),
  ).toHaveCount(1);
});

test('a token unlocks a hidden IOI result where the problem page shows it, without a reload', async ({
  page,
}) => {
  await mockApi(page, 'contestant', { plugins: ['ioi'], contestType: 'ioi' });
  let tokened = false;
  const judged = {
    ...submission(9, 2, 'Accepted'),
    contest_id: 1,
    contest_type: 'ioi',
    problem_id: 1,
    problem_title: 'Sum of Two Integers',
  };
  // At feedback "none" the owner reads the outcome as withheld, status and
  // all, until a token unlocks it.
  const hidden = {
    ...judged,
    status: null,
    verdict: null,
    score: null,
    time_used: null,
    memory_used: null,
    withheld: { reason: 'hidden' },
  };
  const IOI = '**/api/v1/p/ioi/api/plugins/ioi/contests/1';
  await page.route(/\/api\/v1\/contests\/1\/problems$/, (route) =>
    route.fulfill({
      json: [
        {
          contest_id: 1,
          problem_id: 1,
          problem_title: 'Sum of Two Integers',
          label: 'A',
          position: 0,
        },
      ],
    }),
  );
  await page.route(/\/api\/v1\/contests\/1\/problems\/1$/, (route) =>
    route.fulfill({ json: { ...problem(1), default_contest_type: 'ioi' } }),
  );
  await page.route(/\/api\/v1\/contests\/1\/submissions(\?|$)/, (route) =>
    route.fulfill({ json: cursorPage([tokened ? judged : hidden]) }),
  );
  await page.route(`${IOI}/info`, (route) =>
    route.fulfill({
      json: {
        scoring_mode: 'sum_best_subtask',
        feedback_level: 'none',
        scoreboard_visibility: 'all_contest_viewers',
        scoreboard_tiebreaker: 'equal_rank',
        token_mode: 'fixed_budget',
      } satisfies ContestInfo,
    }),
  );
  await page.route(`${IOI}/token-status`, (route) =>
    route.fulfill({
      json: {
        mode: 'fixed_budget',
        available: tokened ? 0 : 1,
        used: tokened ? 1 : 0,
        total: 1,
        next_regen_at: null,
        tokened_submission_ids: tokened ? [9] : [],
        usable_submissions: tokened
          ? []
          : [{ submission_id: 9, problem_id: 1 }],
      } satisfies TokenStatus,
    }),
  );
  await page.route(`${IOI}/submissions/9/token`, (route) => {
    tokened = true;
    return route.fulfill({
      json: { remaining_tokens: 0 } satisfies TokensLeft,
    });
  });

  await page.goto('/contests/1/problems/1?tab=coding');
  await expect(page.getByText('Result hidden').first()).toBeVisible();
  await page
    .getByRole('button', { name: 'Use a token on submission #9' })
    .click();
  await page.getByRole('button', { name: 'Confirm' }).click();
  await expect(page.getByText('Result hidden')).toHaveCount(0);
  await expect(page.getByText('Accepted').first()).toBeVisible();
});

const IOI_CONTEST = '**/api/v1/p/ioi/api/plugins/ioi/contests/1';

/** Whether the viewer spent its token on submission 9. */
type TokenState = { tokened: boolean };

/**
 * Serves `page` an IOI contest at feedback `feedback` with one token and
 * submission 9, whose test case rows read redacted until `state` says the
 * token is spent on it. Its one subtask is `subtaskName`, the empty name
 * of the default subtask of a problem with no subtask config.
 */
async function serveTokenAt(
  page: Page,
  state: TokenState,
  feedback: 'none' | 'subtask_scores' | 'full' = 'subtask_scores',
  subtaskName = 'Small',
  // The judged test case rows a tokened submission shows, each named by its
  // `label` in the problem's one subtask; by default one accepted case.
  cases?: { label: string; test_case_id: number }[],
) {
  await mockApi(page, 'contestant', { plugins: ['ioi'], contestType: 'ioi' });
  const judged = {
    ...submission(9, 2, 'Accepted'),
    contest_id: 1,
    contest_type: 'ioi',
    problem_id: 1,
    problem_title: 'Sum of Two Integers',
  };
  const row = {
    id: 1,
    test_case_id: 101,
    label: 'a',
    verdict: 'Accepted',
    score: 1,
    time_used: 37,
    memory_used: 1024,
  };
  const IOI = '**/api/v1/p/ioi/api/plugins/ioi/contests/1';
  await page.route(/\/api\/v1\/contests\/1\/problems$/, (route) =>
    route.fulfill({
      json: [
        {
          contest_id: 1,
          problem_id: 1,
          problem_title: 'Sum of Two Integers',
          label: 'A',
          position: 0,
        },
      ],
    }),
  );
  await page.route(/\/api\/v1\/contests\/1\/problems\/1$/, (route) =>
    route.fulfill({ json: { ...problem(1), default_contest_type: 'ioi' } }),
  );
  await page.route(/\/api\/v1\/contests\/1\/submissions(\?|$)/, (route) =>
    route.fulfill({ json: cursorPage([judged]) }),
  );
  // Test case rows are redacted at subtask scores until a token unlocks them.
  const shown = cases ?? [row];
  // The host's rows name a case by its id; the subtask config has its label.
  const named = shown.map(({ label: _, ...r }) => r);
  const rows = () =>
    state.tokened
      ? named
      : named.map((r) => ({
          ...r,
          verdict: null,
          score: null,
          time_used: null,
        }));
  await page.route(/\/api\/v1\/submissions\/9(\?|$)/, (route) =>
    route.fulfill({
      json: {
        ...opened(judged),
        files: [{ filename: 'main.cpp', content: 'int main() {}\n' }],
        result: {
          verdict: 'Accepted',
          score: 100,
          time_used: 500,
          memory_used: 1024,
          compile_output: null,
          error_message: null,
          judged_at: judged.created_at,
          judgement_id: 1,
          test_case_results: rows(),
          test_case_pagination: {
            page: 1,
            per_page: 20,
            total: shown.length,
            total_pages: 1,
          },
        },
      },
    }),
  );
  await page.route(/\/api\/v1\/submissions\/9\/judgements\/1(\?|$)/, (route) =>
    route.fulfill({
      json: {
        ...judgement(1, 9),
        test_case_results: rows(),
        test_case_pagination: {
          page: 1,
          per_page: 20,
          total: shown.length,
          total_pages: 1,
        },
      },
    }),
  );
  await page.route(`${IOI}/info`, (route) =>
    route.fulfill({
      json: {
        scoring_mode: 'max_submission',
        feedback_level: feedback,
        scoreboard_visibility: 'all_contest_viewers',
        scoreboard_tiebreaker: 'equal_rank',
        token_mode: 'fixed_budget',
      } satisfies ContestInfo,
    }),
  );
  const subtask = {
    name: subtaskName,
    scoring_method: 'sum' as const,
    max_score: 100,
  };
  await page.route(`${IOI}/problems/1/config`, (route) =>
    route.fulfill({
      json: {
        scoring_mode: 'max_submission',
        feedback_level: feedback,
        max_score: 100,
        subtasks: [
          { ...subtask, test_cases: shown.map((r) => r.label), depends_on: [] },
        ],
        label_map: Object.fromEntries(
          shown.map((r) => [r.label, r.test_case_id]),
        ),
        test_case_max_scores: Object.fromEntries(
          shown.map((r) => [r.label, 1]),
        ),
      } satisfies TaskInfo,
    }),
  );
  await page.route(`${IOI}/submissions/9/subtask-scores`, (route) =>
    route.fulfill({
      json: {
        subtasks: [{ ...subtask, score: 100, gated: false }],
        max_score: 100,
      } satisfies SubtaskScores,
    }),
  );
  await page.route(`${IOI}/token-status`, (route) =>
    route.fulfill({
      json: {
        mode: 'fixed_budget',
        available: state.tokened ? 0 : 1,
        used: state.tokened ? 1 : 0,
        total: 1,
        next_regen_at: null,
        tokened_submission_ids: state.tokened ? [9] : [],
        usable_submissions: state.tokened
          ? []
          : [{ submission_id: 9, problem_id: 1 }],
      } satisfies TokenStatus,
    }),
  );
  await page.route(`${IOI}/submissions/9/token`, (route) => {
    state.tokened = true;
    return route.fulfill({
      json: { remaining_tokens: 0 } satisfies TokensLeft,
    });
  });
}

test('a token at subtask scores shows the test case rows of the submission it unlocks', async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'the sidebar is a sheet there');
  const state = { tokened: false };
  await serveTokenAt(page, state);
  // The submission's own page shows its test case rows redacted.
  await page.goto('/submissions/9');
  await expect(page.getByText('Test Case #1')).toBeVisible();
  await expect(page.getByText(/37\s?ms/)).toHaveCount(0);
  // Spend the token on the problem's page and come back without a reload.
  await page.getByRole('link', { name: 'Back to contest submissions' }).click();
  await page.getByRole('link', { name: 'A Sum of Two Integers' }).click();
  await page.getByRole('button', { name: 'Submit' }).click();
  await page
    .getByRole('button', { name: 'Use a token on submission #9' })
    .click();
  await page.getByRole('button', { name: 'Confirm' }).click();
  await expect(
    page.getByRole('button', { name: 'Use a token on submission #9' }),
  ).toHaveCount(0);
  // Back to the submission's page inside the app, as a link would go.
  await page.evaluate(() => {
    window.history.pushState(null, '', '/submissions/9');
    window.dispatchEvent(new PopStateEvent('popstate'));
  });
  await expect(page.getByText('Test Case #1')).toBeVisible();
  await expect(page.getByText(/37\s?ms/).first()).toBeVisible();
});

test('a token spent in one tab shows the result in another tab already open on it', async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'one check of the tabs is enough');
  const state = { tokened: false };
  await serveTokenAt(page, state);
  // The other tab shows the redacted rows and polls no more: the outcome
  // it may see is final.
  const other = await page.context().newPage();
  await serveTokenAt(other, state);
  await other.goto('/submissions/9');
  await expect(other.getByText('Test Case #1')).toBeVisible();
  await expect(other.getByText(/37\s?ms/)).toHaveCount(0);

  await page.goto('/contests/1/problems/1?tab=coding');
  await page
    .getByRole('button', { name: 'Use a token on submission #9' })
    .click();
  await page.getByRole('button', { name: 'Confirm' }).click();
  await expect(other.getByText(/37\s?ms/).first()).toBeVisible();
});

test('a token spent in one tab shows the IOI breakdown in another tab that read it as hidden', async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'one check of the tabs is enough');
  const state = { tokened: false };
  // At feedback "none" the IOI view hides the outcome until its own token
  // status names the submission tokened.
  await serveTokenAt(page, state, 'none');
  const other = await page.context().newPage();
  await serveTokenAt(other, state, 'none');
  await other.goto('/contests/1/problems/1?tab=coding');
  await other.getByText('#9').first().click();
  await expect(
    other.getByText('Results are not visible for this contest.'),
  ).toBeVisible();

  await page.goto('/contests/1/problems/1?tab=coding');
  await page
    .getByRole('button', { name: 'Use a token on submission #9' })
    .click();
  await page.getByRole('button', { name: 'Confirm' }).click();
  await expect(other.getByText('Tokened').first()).toBeVisible();
  await expect(other.getByText('Small')).toBeVisible();
  await expect(
    other.getByText('Results are not visible for this contest.'),
  ).toHaveCount(0);
});

for (const feedback of ['subtask_scores', 'full'] as const) {
  test(`a problem with no subtask config names its one subtask in the viewer's language (${feedback})`, async ({
    page,
  }) => {
    await serveTokenAt(page, { tokened: false }, feedback, '');
    await page.goto('/contests/1/problems/1?tab=coding');
    await page.getByText('#9').first().click();
    await expect(page.getByText('All tests')).toBeVisible();
  });
}

for (const theme of ['light', 'dark']) {
  test(`a tokened IOI result reads clearly (${theme})`, async ({ page }) => {
    await serveTokenAt(page, { tokened: true });
    await page.addInitScript((t) => localStorage.setItem('theme', t), theme);
    await page.goto('/contests/1/problems/1?tab=coding');
    await page.getByText('#9').first().click();
    // The whole result: the badge, the totals, the subtask and its rows.
    await expect(page.getByText('Tokened').first()).toBeVisible();
    await expect(page.getByText('Small')).toBeVisible();
    await expect(page.getByText(/37\s?ms/).first()).toBeVisible();

    const { violations } = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa'])
      .analyze();
    expect(
      violations.map((v) => ({
        rule: v.id,
        nodes: v.nodes.map((n) => n.target.join(' ')),
      })),
    ).toEqual([]);
  });
}

test('a test case chip at full feedback names its verdict, never its raw points', async ({
  page,
}) => {
  // Under subtask scoring a case's own weight is often 0: an accepted case
  // stores 0 points, which must not read as its result.
  const accepted = {
    id: 1,
    test_case_id: 101,
    label: 'a',
    verdict: 'Accepted',
    score: 0,
    time_used: 37,
    memory_used: 1024,
  };
  // A partial checker gave this case half its credit: it reads apart from
  // a case that earned none.
  const partial = {
    ...accepted,
    id: 2,
    test_case_id: 102,
    label: 'b',
    verdict: 'WrongAnswer',
    score: 0.5,
  };
  const failed = { ...partial, id: 3, test_case_id: 103, label: 'c', score: 0 };
  await serveTokenAt(page, { tokened: true }, 'full', 'Small', [
    accepted,
    partial,
    failed,
  ]);
  await page.goto('/contests/1/submissions/9');
  const chip = page.getByText('#1', { exact: true }).locator('..');
  await expect(chip).toContainText('Accepted');
  await expect(chip.getByText('0', { exact: true })).toHaveCount(0);
  const partialChip = page.getByText('#2', { exact: true }).locator('..');
  await expect(partialChip).toContainText('Partial credit');
  // The verdict is whole, never cut short beside empty room.
  expect(
    await partialChip
      .getByText('Partial credit')
      .evaluate((el) => el.scrollWidth - el.clientWidth),
  ).toBeLessThanOrEqual(0);
  await expect(partialChip.getByText('0.5', { exact: true })).toHaveCount(0);
  const failedChip = page.getByText('#3', { exact: true }).locator('..');
  await expect(failedChip).toContainText('Wrong Answer');
  await expect(failedChip).not.toContainText('Partial credit');
});

test('the end of the contest opens a result its feedback level hid, on a page already open', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await serveTokenAt(page, { tokened: false }, 'subtask_scores');
  let ended = false;
  await page.route(/\/api\/v1\/contests\/1$/, (route) =>
    route.fulfill({
      json: {
        ...RUNNING,
        contest_type: 'ioi',
        phase: ended ? 'ended' : 'running',
      },
    }),
  );
  await page.route(`${IOI_CONTEST}/problems/1/config`, (route) =>
    route.fulfill({
      json: {
        scoring_mode: 'max_submission',
        feedback_level: ended ? 'full' : 'total_only',
        max_score: 100,
        ...(ended && {
          subtasks: [
            {
              name: 'Small',
              scoring_method: 'sum',
              max_score: 100,
              test_cases: ['a'],
              depends_on: [],
            },
          ],
          label_map: { a: 101 },
          test_case_max_scores: { a: 1 },
        }),
      } satisfies TaskInfo,
    }),
  );
  await page.route(`${IOI_CONTEST}/submissions/9/subtask-scores`, (route) =>
    route.fulfill({
      json: {
        subtasks: ended
          ? [
              {
                name: 'Small',
                scoring_method: 'sum',
                score: 100,
                max_score: 100,
                gated: false,
              },
            ]
          : null,
        max_score: 100,
      } satisfies SubtaskScores,
    }),
  );
  await page.goto('/contests/1/submissions/9');
  await expect(page.getByText('Total score', { exact: true })).toBeVisible();
  await expect(page.getByText('Small', { exact: true })).toHaveCount(0);

  ended = true;
  await runClockUntil(page, () =>
    expect(page.getByText('Small', { exact: true })).toBeVisible({
      timeout: 500,
    }),
  );
  await expect(page.getByText('#1', { exact: true })).toBeVisible();
});

test('a subtask breakdown that cannot load shows no zero, and a retry', async ({
  page,
}) => {
  await serveTokenAt(page, { tokened: false });
  let down = true;
  await page.route(`${IOI_CONTEST}/submissions/9/subtask-scores`, (route) =>
    down
      ? route.fulfill({
          status: 503,
          json: { code: 'SERVICE_UNAVAILABLE', message: 'unavailable' },
        })
      : route.fallback(),
  );
  await page.goto('/contests/1/submissions/9');
  const retry = page.getByRole('button', { name: 'Retry', exact: true });
  // Enabled once the page has given up asking on its own.
  await expect(retry).toBeEnabled({ timeout: 15_000 });
  await expect(page.getByText('—/100', { exact: true })).toBeVisible();
  await expect(page.getByText('0/100', { exact: true })).toHaveCount(0);

  down = false;
  await retry.click();
  await expect(page.getByText('100/100', { exact: true })).toHaveCount(2);
});

test('a submission being judged shows no score yet, never 0', async ({
  page,
}) => {
  await serveTokenAt(page, { tokened: false });
  await page.route(`${IOI_CONTEST}/submissions/9/subtask-scores`, (route) =>
    route.fulfill({
      json: { subtasks: null, max_score: null } satisfies SubtaskScores,
    }),
  );
  await page.goto('/contests/1/submissions/9');
  await expect(page.getByText('—/100', { exact: true })).toBeVisible();
  await expect(page.getByText('0/100', { exact: true })).toHaveCount(0);
});

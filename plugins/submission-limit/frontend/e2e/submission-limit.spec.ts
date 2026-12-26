import {
  expect,
  mockApi,
  NOW,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import {
  backToProblemTwo,
  submitButton,
  UNAVAILABLE,
} from '../../../../packages/web/e2e/submit-gate-checks';

const LIMIT =
  /^\/p\/submission-limit\/api\/plugins\/submission-limit\/contests\/1\/problems\/(\d+)\/status$/;

test("one problem's submission limit does not block Submit on the next problem", async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant', {
    plugins: ['submission-limit'],
    pluginRoutes: [
      [
        'GET',
        LIMIT,
        () => ({
          enabled: true,
          submissions_made: 5,
          max_submissions: 5,
          remaining: 0,
          unlimited: false,
          source: 'contest',
        }),
      ],
    ],
  });
  await page.route(
    '**/submission-limit/contests/1/problems/2/status',
    (route) => route.fulfill(UNAVAILABLE),
  );
  await backToProblemTwo(page, '5 / 5');
  await expect(page.getByText('5 / 5')).toHaveCount(0);
  await expect(submitButton(page)).toBeEnabled();
});

test('Submit opens again once staff raise a used-up limit', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  let max = 5;
  await mockApi(page, 'contestant', {
    plugins: ['submission-limit'],
    pluginRoutes: [
      [
        'GET',
        LIMIT,
        () => ({
          enabled: true,
          submissions_made: 5,
          max_submissions: max,
          remaining: max - 5,
          unlimited: false,
          source: 'contest',
        }),
      ],
    ],
  });
  await page.goto('/contests/1/problems/1?tab=coding');
  await expect(page.getByText('5 / 5')).toBeVisible();
  await expect(submitButton(page)).toBeDisabled();
  max = 10;
  await runClockUntil(page, () =>
    expect(page.getByText('5 / 10')).toBeVisible(),
  );
  await expect(submitButton(page)).toBeEnabled();
});

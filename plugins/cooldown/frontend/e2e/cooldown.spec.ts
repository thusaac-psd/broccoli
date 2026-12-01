import {
  expect,
  mockApi,
  NOW,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import {
  backToProblemTwo,
  submitButton,
  UNAVAILABLE,
} from '../../../../packages/web/e2e/submit-gate-checks';

// The cooldown gates Submit on the problem page by its state for the problem
// on screen, from the server, and counts a wait down by the time that has
// passed, not by how many timer ticks the browser ran.

const COOLDOWN =
  /^\/p\/cooldown\/api\/plugins\/cooldown\/contests\/1\/problems\/(\d+)\/status$/;

const problemOf = (url: URL) => Number(url.pathname.split('/').at(-2));

/** Waits per problem, as the cooldown's status route answers them. */
async function openCooldown(page: Page, waits: Record<number, number>) {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant', {
    plugins: ['cooldown'],
    pluginRoutes: [
      [
        'GET',
        COOLDOWN,
        (url) => ({
          enabled: true,
          cooldown_seconds: 60,
          wait_seconds: waits[problemOf(url)] ?? 0,
          source: 'contest',
        }),
      ],
    ],
  });
}

test('a submission in flight blocks Submit for the wait the server reports', async ({
  page,
}) => {
  await openCooldown(page, { 1: 30 });
  await page.goto('/contests/1/problems/1?tab=coding');
  await expect(page.getByText('Wait 30s')).toBeVisible();
  await expect(submitButton(page)).toBeDisabled();
});

test('a cooldown counts down by elapsed time when the timers run late', async ({
  page,
}) => {
  await openCooldown(page, { 1: 30 });
  await page.goto('/contests/1/problems/1?tab=coding');
  await expect(page.getByText('Wait 30s')).toBeVisible();
  // A hidden tab runs a due timer once, however much time passed.
  await page.clock.fastForward(25_000);
  await expect(page.getByText('Wait 5s')).toBeVisible();
});

test("one problem's cooldown does not block Submit on the next problem", async ({
  page,
}) => {
  await openCooldown(page, { 1: 30 });
  await page.route('**/cooldown/contests/1/problems/2/status', (route) =>
    route.fulfill(UNAVAILABLE),
  );
  await backToProblemTwo(page, 'Wait 30s');
  await expect(page.getByText('Wait 30s')).toHaveCount(0);
  await expect(submitButton(page)).toBeEnabled();
});

import {
  contest,
  expect,
  mockApi,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import { STANDINGS } from './routes';

// The staff's overview of an ended contest names final results nobody has
// released, and says nothing once they are out.
const line = { name: /Final results not released/ };

async function openEnded(page: Page, canReveal: boolean) {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.route('**/api/v1/contests/1', (route) =>
    route.fulfill({
      json: {
        ...contest(1, 'Contest 1', -300, -10, 'ended'),
        contest_type: 'icpc',
      },
    }),
  );
  const board = STANDINGS[2] as (url: URL) => Record<string, unknown>;
  await page.route('**/api/v1/p/icpc/**/standings?*', (route) =>
    route.fulfill({
      json: {
        ...board(new URL(route.request().url())),
        phase: 'after',
        can_reveal: canReveal,
      },
    }),
  );
  const read = page.waitForResponse(/\/standings\?/);
  await page.goto('/contests/1');
  await read;
}

test('an ended contest leads to its unreleased results', async ({ page }) => {
  await openEnded(page, true);
  const link = page.getByRole('main').getByRole('link', line);
  await expect(link).toBeVisible();
  await expect(link).toHaveAttribute(
    'href',
    '/contests/1/results-presentation',
  );
});

test('released results need nobody', async ({ page }) => {
  await openEnded(page, false);
  await expect(page.getByText('Nothing is waiting.')).toBeVisible();
  await expect(page.getByRole('main').getByRole('link', line)).toHaveCount(0);
});

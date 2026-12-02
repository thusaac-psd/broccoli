import { expect, mockApi, test } from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';

// The results presentation: the organizer's checklist page, then the
// full-screen board stepped through one press at a time.

const PAGE = '/contests/1/results-presentation';
const RESOLVER = '**/api/v1/p/icpc/api/plugins/icpc/contests/1/resolver';

for (const theme of ['light', 'dark']) {
  test(`admin ${PAGE} (${theme})`, async ({ page }, info) => {
    await checkPage(page, info, {
      viewer: 'admin',
      path: PAGE,
      theme,
      served: { plugins: ['icpc'], contestType: 'icpc' },
    });
  });
}

test('each press reveals one result, never one ahead', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  await expect(page.getByText('The contest has ended')).toBeVisible();
  await expect(
    page.getByText('3 pending results from 2 teams to reveal.'),
  ).toHaveCount(0);
  await expect(
    page.getByText('2 pending results from 2 teams to reveal.'),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Start presentation' }).click();

  const stage = page.getByRole('application', { name: 'Results presentation' });
  await expect(stage).toBeVisible();
  // The frozen board: Carol's frozen cell is still pending.
  await expect(stage.getByText('Carol solves B')).toHaveCount(0);

  await page.keyboard.press('ArrowRight'); // open Carol's pending cell
  await expect(stage.getByText(/Carol solves B/)).toHaveCount(0);
  await page.keyboard.press('PageDown'); // show it
  await expect(
    stage.getByText('Carol solves B and climbs 1 place to #2'),
  ).toBeVisible();

  // Back undoes the result.
  await page.keyboard.press('ArrowLeft');
  await expect(stage.getByText(/Carol solves B/)).toHaveCount(0);
});

test('the champion is honoured before the final standings', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Start presentation' }).click();
  await page.keyboard.press('j');
  const jump = page.getByRole('dialog', { name: 'Jump to team' });
  // Teams are listed by name, never by result.
  await expect(jump.getByRole('option')).toHaveText([/Alice/, /Bob/, /Carol/]);
  await jump.getByRole('button', { name: /Alice/ }).click();
  await page.keyboard.press('ArrowRight'); // Alice's place is final
  await page.keyboard.press('ArrowRight'); // and she is honoured
  await expect(page.getByText('Champion')).toBeVisible();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByText('Final standings').first()).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Publish final standings' }).first(),
  ).toBeVisible();
});

test('a contestant cannot open the presentation', async ({ page }) => {
  await mockApi(page, 'contestant', { plugins: ['icpc'], contestType: 'icpc' });
  await page.goto(PAGE);
  await expect(
    page.getByText('Only contest organizers can present results.'),
  ).toBeVisible();
});

test('a running contest says when its results can be presented', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['icpc'], contestType: 'icpc' });
  await page.route(RESOLVER, (route) =>
    route.fulfill({
      status: 409,
      json: { code: 'icpc.REVEAL_BEFORE_END', message: '' },
    }),
  );
  await page.goto(PAGE);
  await expect(page.getByText('The contest is still running')).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Start presentation' }),
  ).toHaveCount(0);
});

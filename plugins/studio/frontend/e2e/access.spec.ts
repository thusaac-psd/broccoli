import { expect, mockApi, test } from '../../../../packages/web/e2e/api';

// The studio's staff pages opened by somebody who may not run the contest: a
// tablet that scanned the console's address signs in from there, and a
// contestant is told so. Neither is offered a control.

const PAGES = ['', '/setup', '/slates', '/screens'].map(
  (page) => `/contests/1/studio${page}`,
);

/** The pages' own controls, and the retry a refusal cannot use. */
const CONTROLS = /Try again|Take|key|Save|Groups|Screen address/;

for (const address of PAGES) {
  test(`${address} asks a guest to sign in and comes back`, async ({
    page,
  }) => {
    await mockApi(page, 'guest', { plugins: ['studio'] });
    await page.goto(address);
    const main = page.getByRole('main');
    await expect(main.getByText('Sign in to see this.')).toBeVisible();
    await expect(main.getByRole('button', { name: CONTROLS })).toHaveCount(0);
    await main.getByRole('button', { name: 'Sign in' }).click();
    await expect(page).toHaveURL(/\/login/);
  });

  test(`${address} turns a contestant away`, async ({ page }) => {
    await mockApi(page, 'contestant', { plugins: ['studio'] });
    await page.goto(address);
    const main = page.getByRole('main');
    await expect(main.getByText('You do not have permission')).toBeVisible();
    await expect(main.getByRole('button', { name: CONTROLS })).toHaveCount(0);
  });
}

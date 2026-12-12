import { expect, test } from '@playwright/test';

import { mockApi } from './api';

// Going from one contest problem to the next keeps the problem page mounted,
// and the question a contestant then asks must be about the problem on
// screen, not the one the page was first opened on.
test('"Ask about this problem" follows the contestant to the next problem', async ({
  page,
}) => {
  test.skip(
    page.viewportSize()!.width < 768,
    'a phone keeps the problem list behind a menu',
  );
  await mockApi(page, 'contestant');
  const open = (id: number) =>
    page.evaluate((href) => {
      document.querySelector<HTMLAnchorElement>(`a[href="${href}"]`)!.click();
    }, `/contests/1/problems/${id}`);
  const ask = page.getByRole('button', { name: 'Ask about this problem' });
  const about = page.getByRole('dialog').getByRole('combobox');

  await page.goto('/contests/1/problems/1');
  await expect(ask).toBeVisible();
  await open(3);
  await expect(page).toHaveURL(/\/contests\/1\/problems\/3/);
  await ask.click();
  await expect(about).toHaveText('C. Matrix');
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Cancel' })
    .click();

  // Problem A is already loaded, so the page goes straight from C to A
  // without a loading state in between.
  await open(1);
  await expect(page).toHaveURL(/\/contests\/1\/problems\/1/);
  await ask.click();
  await expect(about).toHaveText('A. Sum of Two Integers');
});

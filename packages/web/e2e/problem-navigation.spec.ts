import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW } from './api';

/** A client-side move to another page, as a sidebar link makes. */
async function navigate(page: Page, path: string) {
  await page.evaluate((to) => {
    window.history.pushState({}, '', to);
    window.dispatchEvent(new PopStateEvent('popstate'));
  }, path);
}

// Moving from one problem to another in the sidebar keeps the page mounted
// by the router, and a problem read before shows at once from the cache:
// nothing the page held for the first problem may carry over to the second.
// "Ask about this problem" is about the problem on screen.
test('asking about a problem after switching problems asks about the new one', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  // Problem B is read once, so coming back to it needs no load.
  await page.goto('/contests/1/problems/2');
  await expect(
    page.getByRole('heading', { name: 'Shortest Path' }).first(),
  ).toBeVisible();
  await navigate(page, '/contests/1/problems/1');
  await expect(
    page.getByRole('heading', { name: 'Sum of Two Integers' }).first(),
  ).toBeVisible();

  // Open the dialog once on the first problem, so its state exists.
  const ask = page.getByRole('button', { name: 'Ask about this problem' });
  await ask.click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('combobox')).toContainText(
    'Sum of Two Integers',
  );
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();

  await navigate(page, '/contests/1/problems/2');
  await expect(
    page.getByRole('heading', { name: 'Shortest Path' }).first(),
  ).toBeVisible();

  await ask.click();
  await expect(dialog.getByRole('combobox')).toContainText('Shortest Path');
});

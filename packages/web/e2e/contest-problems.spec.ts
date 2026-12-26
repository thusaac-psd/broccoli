import { expect, type Page, test } from '@playwright/test';

import { contestProblems, mockApi } from './api';

async function openProblems(page: Page, order: number[]) {
  await mockApi(page, 'admin');
  const listed = order.map((id, position) => ({
    ...contestProblems.find((p) => p.problem_id === id)!,
    position,
  }));
  await page.route(/\/api\/v1\/contests\/1\/problems$/, (route) =>
    route.fulfill({ json: listed }),
  );
  const sent: unknown[] = [];
  await page.route(
    /\/api\/v1\/contests\/1\/problems\/reorder$/,
    async (route) => {
      sent.push(route.request().postDataJSON());
      await route.fulfill({ status: 204 });
    },
  );
  await page.goto('/contests/1');
  await page.getByRole('button', { name: 'Contest problems' }).click();
  return sent;
}

const dialog = (page: Page) =>
  page.getByRole('dialog', { name: 'Contest problems' });

test('a problem moves up in the contest and keeps its label', async ({
  page,
}) => {
  const sent = await openProblems(page, [1, 2, 3]);
  await dialog(page)
    .getByRole('button', { name: /^Move .* up$/ })
    .nth(1)
    .click();
  await expect
    .poll(() => sent)
    .toEqual([expect.objectContaining({ problem_ids: [2, 1, 3] })]);
  expect(sent[0]).not.toMatchObject({ relabel: true });
});

// Contestants see new labels at once, so changing them all is confirmed.
test('labels out of order are redone in one go, once confirmed', async ({
  page,
}) => {
  const sent = await openProblems(page, [2, 1, 3]);
  await dialog(page).getByRole('button', { name: 'Relabel in order' }).click();
  expect(sent).toEqual([]);
  await page
    .getByRole('alertdialog')
    .or(page.getByRole('dialog', { name: /^Relabel the problems/ }))
    .getByRole('button', { name: 'Relabel in order' })
    .click();
  await expect
    .poll(() => sent)
    .toEqual([{ problem_ids: [2, 1, 3], relabel: true }]);
});

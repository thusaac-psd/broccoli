import { expect, test } from '@playwright/test';

import { mockApi } from './api';

const SETTER = { user_id: 5, username: 'setter', display_name: 'Sam Setter' };
const HEAD = { user_id: 1, username: 'admin', display_name: 'Admin' };

// A judge who answers everything assigns judges to a problem from the desk;
// each change is sent as the problem's whole set of judges.
test('a head judge assigns a judge to a problem', async ({ page }) => {
  await mockApi(page, 'admin');
  let problems: { problem_id: number; judges: (typeof SETTER)[] }[] = [];
  const sent: unknown[] = [];
  await page.route(
    /\/api\/v1\/contests\/1\/clarifications\/judges(\/\d+)?$/,
    async (route) => {
      if (route.request().method() === 'PUT') {
        const body = route.request().postDataJSON() as { user_ids: number[] };
        sent.push(body);
        problems = body.user_ids.length
          ? [{ problem_id: 1, judges: [SETTER] }]
          : [];
      }
      await route.fulfill({
        json: {
          problems,
          candidates: [HEAD, SETTER],
          mine: [],
          can_assign: true,
        },
      });
    },
  );
  await page.goto('/contests/1/QA');
  await page.getByRole('button', { name: 'Judges' }).click();
  const dialog = page.getByRole('dialog', { name: 'Who answers what' });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText('Any judge')).toHaveCount(3);
  await dialog.getByRole('button', { name: /^Change who answers A\./ }).click();
  await page
    .getByRole('menuitemcheckbox', { name: 'Sam Setter (setter)' })
    .click();
  await expect.poll(() => sent).toEqual([{ user_ids: [5] }]);
  // The menu stays open for picking several; Escape closes it alone.
  await page.keyboard.press('Escape');
  await expect(dialog.getByText('Sam Setter (setter)')).toBeVisible();
});

// A judge assigned to problems is told which, filters among those alone and
// is not offered the assignments.
test('an assigned judge sees their scope and cannot reassign', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route(/\/api\/v1\/contests\/1\/clarifications\/judges$/, (route) =>
    route.fulfill({
      json: {
        problems: [{ problem_id: 2, judges: [HEAD] }],
        candidates: [HEAD, SETTER],
        mine: [2],
        can_assign: false,
      },
    }),
  );
  await page.goto('/contests/1/QA');
  await expect(
    page.getByText('You answer B and general questions'),
  ).toBeVisible();
  await expect(page.getByRole('button', { name: 'Judges' })).toHaveCount(0);
  await page.getByRole('combobox', { name: /problem/i }).click();
  await expect(page.getByRole('option')).toHaveCount(3);
});

import { expect, test } from '@playwright/test';

import {
  listed,
  mockApi,
  NOW,
  numberedPage,
  runClockUntil,
  RUNNING,
} from './api';

const MINUTE = { stepMs: 30_000, steps: 6 };

// A contest is not found until it is activated. A page opened before that
// fills in by itself once it is: a hall screen has nobody to reload it.
for (const [what, path, api] of [
  ['public ranking', '/public/contests/1/ranking', /\/contests\/1\/spectate$/],
  ['contest page', '/contests/1', /\/api\/v1\/contests\/1$/],
] as const) {
  test(`a ${what} opened before the contest shows once it is activated`, async ({
    page,
  }) => {
    await page.clock.install({ time: NOW });
    await mockApi(page, 'contestant');
    let activated = false;
    await page.route(api, (route) =>
      activated
        ? route.fallback()
        : route.fulfill({
            status: 404,
            json: { code: 'NOT_FOUND', message: 'Contest not found' },
          }),
    );
    const title = page.getByRole('heading', { name: RUNNING.title });
    await page.goto(path);
    await expect(page.getByText(/not found|not public/i).first()).toBeVisible();

    activated = true;
    await runClockUntil(
      page,
      () => expect(title.first()).toBeVisible({ timeout: 500 }),
      MINUTE,
    );
  });
}

test('the home page shows the first contest once it is activated', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let activated = false;
  await page.route(/\/api\/v1\/contests(\?|$)/, (route) =>
    route.fulfill({ json: numberedPage(activated ? [listed(RUNNING)] : []) }),
  );
  await page.goto('/');
  await expect(page.getByText(/no contests/i).first()).toBeVisible();

  activated = true;
  await runClockUntil(
    page,
    () => expect(page).toHaveURL(/\/contests\/1$/, { timeout: 500 }),
    MINUTE,
  );
});

// The box follows the address: Back (or the logo) to the whole list is not
// undone by the text it still holds.
test('going back from a contest search shows every contest again', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  const others = [2, 3].map((id) =>
    listed({ ...RUNNING, id, title: `Contest ${id}` }),
  );
  await page.route(/\/api\/v1\/contests(\?|$)/, (route) => {
    const search = new URL(route.request().url()).searchParams.get('search');
    return route.fulfill({
      json: numberedPage(
        others.filter((c) => !search || c.title.includes(search)),
      ),
    });
  });
  await page.goto('/');
  const box = page.getByRole('searchbox');
  await box.fill('Contest 2');
  await runClockUntil(
    page,
    () => expect(page).toHaveURL(/query=Contest/, { timeout: 500 }),
    { stepMs: 300 },
  );
  await expect(page.getByRole('link', { name: /Contest 3/ })).toHaveCount(0);

  await page.evaluate(() => {
    history.pushState(history.state, '', '/');
    dispatchEvent(new PopStateEvent('popstate', { state: history.state }));
  });
  await expect(box).toHaveValue('');
  await page.clock.runFor(1_000);
  await expect(page).not.toHaveURL(/query=/);
  await expect(page.getByRole('link', { name: /Contest 3/ })).toBeVisible();
});

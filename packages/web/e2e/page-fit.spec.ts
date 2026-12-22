import { expect, test } from '@playwright/test';

import { mockApi, type Viewer } from './api';

// Pages centred in the window, and pages whose panes fill the rest of it
// (`useFillHeight`), end exactly at its bottom: no page scrollbar for the few
// pixels a guessed header height (`calc(100dvh - 18rem)`) or a
// `min-h-screen` under the phone's top bar adds.
const PAGES: { viewer: Viewer; path: string; fills?: boolean }[] = [
  { viewer: 'guest', path: '/login' },
  { viewer: 'guest', path: '/register' },
  { viewer: 'admin', path: '/contests/1/qa', fills: true },
  // No questions yet: the page says so, centred, with no panes.
  { viewer: 'contestant', path: '/contests/1/qa' },
  // The diff is as tall as its code: a short compare page has no scrollbar.
  { viewer: 'admin', path: '/contests/1/submissions/compare?a=1&b=2' },
  { viewer: 'admin', path: '/submissions/compare?a=1&b=2' },
];

for (const { viewer, path, fills } of PAGES) {
  for (const height of [800, 1100]) {
    test(`${viewer} ${path} ends at the bottom of a ${height}px window`, async ({
      page,
    }, info) => {
      // On a phone the panes stack and scroll with the page by design.
      test.skip(info.project.name === 'phone' && !!fills);
      await page.setViewportSize({
        width: info.project.name === 'phone' ? 390 : 1440,
        height,
      });
      await mockApi(page, viewer);
      await page.goto(path);
      await page.waitForLoadState('networkidle');
      const filled = page.locator('[style*="--fill-height"]');
      if (fills) await expect(filled).toHaveCount(1);
      const overflow = () =>
        page.evaluate(
          () =>
            document.documentElement.scrollHeight -
            document.documentElement.clientHeight,
        );
      await expect.poll(overflow).toBe(0);
      if (fills) {
        // It fills the window, not just fits in it: a taller window makes
        // the pane taller by as much, and the page still ends at its bottom.
        const before = (await filled.boundingBox())!.height;
        await page.setViewportSize({ width: 1440, height: height + 300 });
        await expect
          .poll(async () => (await filled.boundingBox())!.height - before)
          .toBe(300);
        await expect.poll(overflow).toBe(0);
      }
    });
  }
}

// Beside the sidebar a tablet has half its width left: the overview stacks
// there, so a problem's title is not squeezed to a word a line.
test('a problem title takes one line on a tablet overview', async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'a tablet-width check');
  await page.setViewportSize({ width: 820, height: 1180 });
  await mockApi(page, 'contestant');
  await page.goto('/contests/1');
  const title = page
    .getByRole('main')
    .getByText('Shortest Path on a Very Long Named Grid Problem')
    .first();
  await expect(title).toBeVisible();
  expect((await title.boundingBox())!.height).toBeLessThan(30);
});

test('a contestant on a staff page is told so and led to their contests', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await page.goto('/contests');
  const alert = page.getByRole('alert');
  await expect(alert).toContainText("You don't have access to this page.");
  await alert.getByRole('link', { name: 'Contest selector' }).click();
  await expect(page).toHaveURL(/\/$/);
});

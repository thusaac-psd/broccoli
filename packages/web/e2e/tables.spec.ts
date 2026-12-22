import { expect, test } from '@playwright/test';

import { mockApi, numberedPage, problemRow } from './api';

const TABLE_PAGES = [
  '/admin',
  '/contests',
  '/problems',
  '/admin/users',
  '/admin/submissions',
  '/contests/1/submissions',
];

// On a phone a wide table scrolls sideways inside its frame. Its tokens (a
// header, a date, a time) never break inside a word to fit, which in Chinese
// (no spaces) would stack a date one character per line; its prose (a
// title) wraps the way the language does instead of widening the table.
//
// Each table is measured at the narrowest it can lay out (`width: 0`):
// there only what keeps a token whole holds it together, so the check does
// not depend on the fonts a machine happens to have.
for (const path of TABLE_PAGES) {
  test(`${path} in Chinese keeps table tokens whole on a phone`, async ({
    page,
  }, info) => {
    test.skip(info.project.name !== 'phone', 'a phone-width check');
    await mockApi(page, 'admin');
    await page.addInitScript(() =>
      localStorage.setItem('broccoli-locale', 'zh-CN'),
    );
    await page.goto(path);
    await page.waitForLoadState('networkidle');
    await expect(page.locator('table').first()).toBeVisible();
    await page.addStyleTag({ content: 'table { width: 0 !important; }' });

    const broken = await page.evaluate(() => {
      const found: string[] = [];
      for (const token of Array.from(
        document.querySelectorAll('table th, table time'),
      )) {
        const walker = document.createTreeWalker(token, NodeFilter.SHOW_TEXT);
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
          const text = node.textContent?.trim() ?? '';
          if (!text) continue;
          const range = document.createRange();
          range.selectNodeContents(node);
          const lines = new Set(
            Array.from(range.getClientRects()).map((rect) =>
              Math.round(rect.top),
            ),
          ).size;
          if (lines > text.split(/\s+/).length) found.push(text);
        }
      }
      return found;
    });
    expect(broken).toEqual([]);
  });
}

test('a long Chinese title wraps inside a phone screen instead of widening its table', async ({
  page,
}, info) => {
  test.skip(info.project.name !== 'phone', 'a phone-width check');
  const title =
    '给定一个由若干整数组成的序列请你计算其中所有连续子序列之和的最大值并输出该值以及取得该值的子序列起止位置';
  await mockApi(page, 'admin');
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  await page.route(/\/api\/v1\/problems\?/, (route) =>
    route.fulfill({ json: numberedPage([{ ...problemRow(1), title }]) }),
  );
  await page.goto('/problems');
  const cell = page.locator('td', { hasText: title });
  await expect(cell).toBeVisible();
  const width = (await cell.boundingBox())!.width;
  expect(width).toBeLessThan(page.viewportSize()!.width);
});

// A table wider than its frame scrolls under its row actions, which stay at
// the frame's end.
test('a row keeps its actions in view in a table wider than the screen', async ({
  page,
}, info) => {
  if (info.project.name !== 'phone')
    await page.setViewportSize({ width: 1024, height: 768 });
  await mockApi(page, 'admin');
  await page.goto('/contests');
  const table = page.locator('table').first();
  const actions = table.locator('tbody tr').first().getByRole('button').last();
  await expect(actions).toBeVisible();
  const frame = table.locator('xpath=..');
  expect(
    await frame.evaluate((el) => el.scrollWidth - el.clientWidth),
  ).toBeGreaterThan(0);
  for (const end of [false, true]) {
    if (end) await frame.evaluate((el) => el.scrollTo(el.scrollWidth, 0));
    await expect(actions).toBeInViewport({ ratio: 1 });
  }
  // What scrolls under the pinned cells never shows through them.
  for (const cell of [
    table.locator('thead th').last(),
    table.locator('tbody tr').first().locator('td').last(),
  ])
    expect(
      await cell.evaluate((el) => getComputedStyle(el).backgroundColor),
    ).not.toMatch(/, 0\)$|\/ 0(\.\d+)?\)$/);
});

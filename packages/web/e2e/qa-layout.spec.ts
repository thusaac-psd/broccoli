import { expect, test } from '@playwright/test';

import { mockApi, NOW } from './api';

const ANNOUNCEMENT = {
  id: 7,
  contest_id: 1,
  author_id: 1,
  author_name: 'admin',
  content: 'Problem B: the limit on n is 10^5, not 10^6.',
  clarification_type: 'announcement',
  recipient_id: null,
  recipient_name: null,
  is_public: true,
  replies: [],
  resolved: false,
  resolved_at: null,
  resolved_by: null,
  resolved_by_name: null,
  problem_id: null,
  claimed_by: null,
  claimed_by_name: null,
  claimed_at: null,
  created_at: new Date(NOW).toISOString(),
  updated_at: new Date(NOW).toISOString(),
};

// On a desktop the Q&A list and the open thread fill the window down to the
// page's bottom padding, however few questions there are, and scroll inside.
for (const role of ['admin', 'contestant'] as const) {
  test(`the ${role}'s Q&A panes fill the window on a desktop`, async ({
    page,
  }) => {
    test.skip(
      page.viewportSize()!.width < 768,
      'a phone shows one pane at a time',
    );
    await mockApi(page, role);
    await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
      route.fulfill({ json: { data: [ANNOUNCEMENT] } }),
    );
    await page.goto('/contests/1/QA');
    const panes = page
      .getByRole('region', { name: 'Questions' })
      .locator('xpath=..');
    await expect(panes).toBeVisible();
    const fillsWindow = async () => {
      const box = await panes.boundingBox();
      const height = page.viewportSize()!.height;
      return Math.abs(box!.y + box!.height - (height - 24));
    };
    await expect.poll(fillsWindow).toBeLessThanOrEqual(2);
    await page.setViewportSize({ width: 1280, height: 1000 });
    await expect.poll(fillsWindow).toBeLessThanOrEqual(2);
  });
}

// The problem page's Q&A strip keeps its count on one line: a long newest
// message is what gives way, cut short with an ellipsis.
for (const [locale, label] of [
  ['en', '1 clarification'],
  ['zh-CN', '1 条答疑'],
] as const) {
  for (const width of [390, 700, 1280]) {
    test(`the problem page's Q&A count stays on one line (${locale}, ${width}px)`, async ({
      page,
    }) => {
      await page.setViewportSize({ width, height: 800 });
      await page.addInitScript(
        (l) => localStorage.setItem('broccoli-locale', l),
        locale,
      );
      await mockApi(page, 'admin');
      await page.route(
        /\/api\/v1\/contests\/1\/clarifications(\?|$)/,
        (route) =>
          route.fulfill({
            json: {
              data: [
                {
                  ...ANNOUNCEMENT,
                  problem_id: 1,
                  content: 'A long announcement about this problem. '.repeat(
                    12,
                  ),
                },
              ],
            },
          }),
      );
      await page.goto('/contests/1/problems/1');
      const count = page.getByText(label, { exact: true });
      await expect(count).toBeVisible();
      const lines = await count.evaluate(
        (el) =>
          el.getBoundingClientRect().height /
          parseFloat(getComputedStyle(el).lineHeight),
      );
      expect(lines).toBeLessThan(1.5);
    });
  }
}

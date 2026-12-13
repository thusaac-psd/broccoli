// A screen page (a plugin page with `frame = "none"`, under `/screen/`) is
// what streaming software shows over video: the plugin's page alone, on a
// transparent background, with no app around it, no sign-in, and nothing of
// the host's on screen whatever happens.
import { expect, type Page, test } from '@playwright/test';

import { mockApi } from './api';

const PLUGIN = 'sample-screens';

const MODULE = `
import { createElement } from 'react';
export function Board() {
  return createElement('p', { id: 'board' }, 'Board for ' + location.hash);
}
export function Crash() {
  throw new Error('the page broke');
}
`;

async function serveScreens(page: Page) {
  await page.route(`**/assets/${PLUGIN}/index.js`, (route) =>
    route.fulfill({ contentType: 'text/javascript', body: MODULE }),
  );
  const unanswered = await mockApi(page, 'guest', {
    pluginRoutes: [
      [
        'GET',
        /^\/plugins\/active$/,
        () => [
          {
            id: PLUGIN,
            name: PLUGIN,
            entry: `/assets/${PLUGIN}/index.js`,
            components: { SampleBoard: 'Board', SampleCrash: 'Crash' },
            slots: [],
            css: [],
            routes: [
              {
                path: '/screen/contests/:contestId/board',
                component: 'SampleBoard',
                title: 'sample.board',
                frame: 'none',
              },
              {
                path: '/screen/contests/:contestId/crash',
                component: 'SampleCrash',
                title: 'sample.crash',
                frame: 'none',
              },
            ],
          },
        ],
      ],
    ],
  });
  const asked: string[] = [];
  page.on('request', (request) => {
    const { pathname } = new URL(request.url());
    if (pathname.startsWith('/api/')) asked.push(pathname);
  });
  return { unanswered, asked };
}

async function backgroundOf(page: Page, selector: 'html' | 'body') {
  return page
    .locator(selector)
    .evaluate((el) => getComputedStyle(el).backgroundColor);
}

test('a screen page shows the plugin page alone, see-through, in the language its address asks', async ({
  page,
}) => {
  const { unanswered, asked } = await serveScreens(page);
  await page.goto('/screen/contests/1/board#key=bk_sample&lang=zh-CN');
  await expect(page.locator('#board')).toHaveText(
    'Board for #key=bk_sample&lang=zh-CN',
  );
  await expect(page.locator('html')).toHaveClass(/\bscreen\b/);
  await expect(page.locator('html')).toHaveAttribute('lang', 'zh-CN');
  expect(await backgroundOf(page, 'html')).toBe('rgba(0, 0, 0, 0)');
  expect(await backgroundOf(page, 'body')).toBe('rgba(0, 0, 0, 0)');
  // The page is all there is: no sidebar, no menu, no skip link.
  await expect(page.locator('body')).toHaveText(
    'Board for #key=bk_sample&lang=zh-CN',
  );
  // It never signs in: a screen is opened by a key, not by a person.
  expect(asked.filter((path) => path.startsWith('/api/v1/auth'))).toEqual([]);
  expect(unanswered).toEqual([]);
});

test('a screen page that breaks shows nothing, never an error page', async ({
  page,
}) => {
  const { unanswered } = await serveScreens(page);
  // React reports what the route's error boundary caught.
  const crashed = page.waitForEvent(
    'console',
    (message) =>
      message.type() === 'error' && message.text().includes('the page broke'),
  );
  await page.goto('/screen/contests/1/crash');
  await crashed;
  await expect(page.locator('html')).toHaveClass(/\bscreen\b/);
  await expect(page.locator('body')).toHaveText('');
  expect(await backgroundOf(page, 'body')).toBe('rgba(0, 0, 0, 0)');
  // Operators hear of it the way they hear of any browser's crash.
  await expect.poll(() => unanswered).toContain('POST /telemetry/errors');
  expect(
    unanswered.filter((call) => call !== 'POST /telemetry/errors'),
  ).toEqual([]);
});

test('an address under /screen/ that no plugin serves shows nothing', async ({
  page,
}) => {
  const { unanswered } = await serveScreens(page);
  const warned = page.waitForEvent(
    'console',
    (message) =>
      message.type() === 'warning' &&
      message.text().includes('No screen page is registered'),
  );
  await page.goto('/screen/contests/1/nothing');
  await warned;
  await expect(page.locator('body')).toHaveText('');
  expect(unanswered).toEqual([]);
});

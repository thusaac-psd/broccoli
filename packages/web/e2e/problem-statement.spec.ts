import { readFileSync } from 'node:fs';

import { expect, type Page, test } from '@playwright/test';

import { contest, mockApi, NOW, problem, runClockUntil, RUNNING } from './api';
import { sendLiveChange, serveLiveStream, settleLive } from './live';

const PIXEL = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
  'base64',
);
const FIGURE = '/api/v1/problems/1/attachments/figure';
const FILE = '/api/v1/problems/1/attachments/file';

const samplePath = /\/api\/v1\/contests\/1\/problems\/1\/samples\/(\d+)$/;

/** Problem 1 with a figure, a file link and `sizes.length` samples. */
const statement = (
  content: string,
  sizes: number[],
  updatedMinute = 0,
): Record<string, unknown> => ({
  ...problem(1),
  content: `${content}\n\n![figure](${FIGURE})\n\n[Files](${FILE})`,
  updated_at: new Date(NOW - (60 - updatedMinute) * 60_000).toISOString(),
  samples: sizes.map((size, i) => ({
    id: i + 1,
    input_size: size,
    output_size: 2,
    description: null,
  })),
});

async function serveProblem(
  page: Page,
  answer: () => Record<string, unknown> | null,
) {
  await page.route(/\/api\/v1\/contests\/1\/problems\/1$/, (route) => {
    const json = answer();
    return json
      ? route.fulfill({ json })
      : route.fulfill({ status: 502, body: 'Bad Gateway' });
  });
}

async function serveSamples(page: Page, input: (id: number) => string | null) {
  await page.route(samplePath, (route) => {
    const id = Number(samplePath.exec(route.request().url())![1]);
    const text = input(id);
    if (text === null) {
      return route.fulfill({
        status: 404,
        json: { code: 'NOT_FOUND', message: '' },
      });
    }
    return route.fulfill({
      json: {
        id,
        problem_id: 1,
        label: String(id),
        position: id,
        score: 0,
        is_sample: true,
        description: null,
        created_at: new Date(NOW).toISOString(),
        input: { state: 'text', text },
        input_size: text.length,
        input_preview: text.slice(0, 100),
        expected_output: { state: 'text', text: `out${id}` },
        output_size: 4,
        output_preview: `out${id}`,
      },
    });
  });
}

/** Tells the page it was hidden and shown again, as a tab return does. */
const returnToTab = (page: Page) =>
  page.evaluate(() =>
    document.dispatchEvent(new Event('visibilitychange', { bubbles: true })),
  );

const paragraph = (page: Page, text: string) =>
  page.getByRole('paragraph').filter({ hasText: text });

test('a refresh that fails keeps the statement, says so, and catches up by itself', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let down = false;
  let text = 'n is at most 10.';
  await serveProblem(page, () => (down ? null : statement(text, [3])));
  await serveSamples(page, () => '1 2');
  await page.route(`**/attachments/figure`, (route) =>
    route.fulfill({ body: PIXEL, contentType: 'image/png' }),
  );
  await page.goto('/contests/1/problems/1');
  await expect(paragraph(page, 'n is at most 10.')).toBeVisible();
  await expect(page.getByText('1 2', { exact: true })).toBeVisible();

  down = true;
  // Past the time an answer counts as fresh.
  await page.clock.setFixedTime(NOW + 60_000);
  await returnToTab(page);
  await runClockUntil(
    page,
    () =>
      expect(page.getByText('Could not refresh')).toBeVisible({ timeout: 500 }),
    { stepMs: 2_000 },
  );
  await expect(paragraph(page, 'n is at most 10.')).toBeVisible();
  await expect(page.getByText('1 2', { exact: true })).toBeVisible();
  await expect(
    page.getByRole('heading', { name: /Sum of Two Integers/ }),
  ).toBeVisible();

  down = false;
  text = 'n is at most 20.';
  await runClockUntil(page, () =>
    expect(paragraph(page, 'n is at most 20.')).toBeVisible({ timeout: 500 }),
  );
  await expect(page.getByText('Could not refresh')).toHaveCount(0);
});

test('a render keeps the statement in place, and a figure that failed is asked for again', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  await serveProblem(page, () => statement('Keep me.', [3]));
  await serveSamples(page, () => '1 2');
  let figures = 0;
  await page.route(`**/attachments/figure`, (route) => {
    figures += 1;
    return figures === 1
      ? route.fulfill({ status: 502, body: 'Bad Gateway' })
      : route.fulfill({ body: PIXEL, contentType: 'image/png' });
  });
  await page.goto('/contests/1/problems/1');
  const kept = await paragraph(page, 'Keep me.').elementHandle();
  const figure = page.getByRole('img', { name: 'figure' });
  await runClockUntil(
    page,
    () =>
      expect(figure).toHaveAttribute('src', /^blob:/, {
        timeout: 500,
      }),
    { stepMs: 2_000 },
  );
  expect(figures).toBe(2);

  await page.getByRole('button', { name: 'Copy', exact: true }).first().click();
  await page.clock.runFor(2_000);
  expect(await kept!.evaluate((node) => node.isConnected)).toBe(true);
  expect(figures).toBe(2);
});

test('one sample that does not load leaves the others, and a long one scrolls in its box', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  const long = Array.from({ length: 400 }, (_, i) => `row ${i}`).join('\n');
  await serveProblem(page, () => statement('Rows.', [3, long.length, 20_000]));
  await serveSamples(page, (id) =>
    id === 1 ? null : id === 2 ? long : 'huge',
  );
  await page.goto('/contests/1/problems/1');
  const box = page.locator('pre', { hasText: 'row 399' });
  await expect(box).toBeVisible();
  const { client, scroll } = await box.evaluate((node) => ({
    client: node.clientHeight,
    scroll: node.scrollHeight,
  }));
  expect(client).toBeLessThanOrEqual(320);
  expect(scroll).toBeGreaterThan(client);
  await expect(
    page.getByRole('button', { name: /Download sample1\.in/ }),
  ).toBeVisible();
  // Past the inline limit, only the input is a download.
  await expect(
    page.getByRole('button', { name: /Download sample3\.in/ }),
  ).toBeVisible();
  await expect(page.getByText('out3', { exact: true })).toBeVisible();
});

test('a correction reaches a page that is open, with its samples and figures', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await serveLiveStream(page);
  await mockApi(page, 'contestant');
  let corrected = false;
  await serveProblem(page, () =>
    corrected
      ? statement('n is at most 20.', [3], 30)
      : statement('n is at most 10.', [3]),
  );
  await serveSamples(page, () => (corrected ? '3 4' : '1 2'));
  let figures = 0;
  await page.route(`**/attachments/figure`, (route) => {
    figures += 1;
    return route.fulfill({ body: PIXEL, contentType: 'image/png' });
  });
  await page.goto('/contests/1/problems/1');
  await expect(page.getByText('1 2', { exact: true })).toBeVisible();
  await settleLive(page);
  await expect.poll(() => figures).toBe(1);

  // A change to the contest alone reads neither samples nor figures again.
  await sendLiveChange(page, { topic: 'contest', contest: 1 });
  await page.clock.runFor(3_000);
  await expect(page.getByText('This problem was updated at')).toHaveCount(0);
  expect(figures).toBe(1);

  corrected = true;
  await sendLiveChange(page, { topic: 'contest', contest: 1 });
  await page.clock.runFor(3_000);
  await expect(paragraph(page, 'n is at most 20.')).toBeVisible();
  await expect(page.getByText('3 4', { exact: true })).toBeVisible();
  await expect.poll(() => figures).toBe(2);
  const notice = page
    .getByRole('status')
    .filter({ hasText: 'This problem was updated at' });
  await expect(notice).toBeVisible();
  await notice.getByRole('button', { name: 'Close' }).click();
  await expect(notice).toHaveCount(0);
});

test('a file of the statement downloads under its own name, and says when it cannot', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await serveProblem(page, () => statement('Read the file.', []));
  let down = false;
  await page.route('**/attachments/figure', (route) =>
    route.fulfill({ body: PIXEL, contentType: 'image/png' }),
  );
  await page.route('**/attachments/file', (route) =>
    down
      ? route.fulfill({
          status: 404,
          json: { code: 'NOT_FOUND', message: '' },
        })
      : route.fulfill({
          body: 'pdf',
          headers: {
            'content-disposition': `attachment; filename=".pdf"; filename*=UTF-8''%E9%A2%98%E9%9D%A2.pdf`,
          },
        }),
  );
  // The name the page asks for: what the browser saves it as is up to the
  // machine's locale.
  await page.addInitScript(() => {
    document.addEventListener(
      'click',
      ({ target }) => {
        if (target instanceof HTMLAnchorElement && target.download) {
          document.documentElement.dataset.saved = target.download;
        }
      },
      true,
    );
  });
  await page.goto('/contests/1/problems/1');
  const link = page.getByRole('link', { name: 'Files' });
  const download = page.waitForEvent('download');
  await link.click();
  const file = await download;
  expect(readFileSync(await file.path(), 'utf8')).toBe('pdf');
  await expect(page.locator('html')).toHaveAttribute('data-saved', '题面.pdf');

  down = true;
  await link.click();
  await expect(
    page.getByText('It no longer exists, or you cannot see it.'),
  ).toBeVisible();
  expect(page.context().pages()).toHaveLength(1);
});

test('a problem opened before the start counts down, asks for nothing, and opens at the start', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant', { dateFollowsClock: true });
  let started = false;
  await page.route(/\/api\/v1\/contests\/1$/, (route) =>
    route.fulfill({
      json: contest(1, RUNNING.title, 5, 240, started ? 'running' : 'upcoming'),
    }),
  );
  let reads = 0;
  await serveProblem(page, () => {
    reads += 1;
    return { ...problem(1), content: 'Open now.' };
  });
  await page.goto('/contests/1/problems/1');
  await expect(
    page.getByText('Problems will be available after the contest starts.'),
  ).toBeVisible();
  await expect(page.getByText('Starts in')).toBeVisible();
  await page.clock.runFor(4 * 60_000);
  expect(reads).toBe(0);

  started = true;
  await runClockUntil(
    page,
    () => expect(paragraph(page, 'Open now.')).toBeVisible({ timeout: 500 }),
    { stepMs: 5_000 },
  );
});

test("a contest's rules are all on its overview", async ({ page }) => {
  await mockApi(page, 'contestant');
  const rules = Array.from({ length: 12 }, (_, i) => `- Rule ${i + 1}`);
  await page.route(/\/api\/v1\/contests\/1$/, (route) =>
    route.fulfill({
      json: {
        ...RUNNING,
        description: `**注意：**守则\n\n${rules.join('\n')}`,
      },
    }),
  );
  await page.goto('/contests/1');
  await expect(page.locator('strong', { hasText: '注意：' })).toBeVisible();
  await expect(page.getByText('Rule 12', { exact: true })).toBeInViewport();
});

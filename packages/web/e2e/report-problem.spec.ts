import { expect, test } from '@playwright/test';

import { mockApi, problem } from './api';

// A contestant's report carries a picture of the page as they saw it (the
// dialog left out) and the steps that led to it, never what they typed;
// they see both before sending and can leave the picture out.
test('a report attaches a screenshot the contestant can leave out, and their steps', async ({
  page,
}, info) => {
  const openReport = async () => {
    // On a phone the menu is in the sidebar's sheet, which stays open
    // behind the dialog.
    const menu = page.getByRole('button', { name: 'Alice' });
    if (info.project.name === 'phone' && !(await menu.isVisible())) {
      await page.getByRole('button', { name: 'Toggle sidebar' }).click();
    }
    await menu.click();
    await page
      .getByRole('menuitem', { name: 'Report a technical problem' })
      .click();
  };
  await mockApi(page, 'contestant');
  const sent: Record<string, unknown>[] = [];
  await page.route('**/api/v1/telemetry/issues', (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body.kind === 'report') sent.push(body);
    return route.fulfill({ status: 204 });
  });
  await page.goto('/contests/1');
  await openReport();

  const dialog = page.getByRole('dialog', {
    name: 'Report a technical problem',
  });
  const preview = dialog.getByRole('img', { name: 'Screenshot of the page' });
  await expect(preview).toBeVisible();
  // The picture is of the page, not of the dialog over it: no darkened
  // backdrop, so its top-left corner is the page's own light background.
  const corner = await preview.evaluate((img: HTMLImageElement) => {
    const canvas = document.createElement('canvas');
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    const ctx = canvas.getContext('2d')!;
    ctx.drawImage(img, 0, 0);
    const [r, g, b] = ctx.getImageData(2, 2, 1, 1).data;
    return (r! + g! + b!) / 3;
  });
  expect(corner).toBeGreaterThan(180);

  await dialog.getByText('Show steps').click();
  await expect(dialog.getByText('Opened /contests/1')).toBeVisible();
  await expect(dialog.getByText('Clicked “Alice”')).toBeVisible();

  await dialog.getByLabel("What's happening?").fill('secret words I typed');
  await dialog.getByRole('button', { name: 'Send' }).click();
  await expect.poll(() => sent.length).toBe(1);
  const report = sent[0]!;
  expect(typeof report.screenshot).toBe('string');
  expect(
    Buffer.from(report.screenshot as string, 'base64').subarray(0, 3),
  ).toEqual(Buffer.from([0xff, 0xd8, 0xff]));
  const steps = (report.detail as { steps: { kind: string; label: string }[] })
    .steps;
  expect(steps[0]).toMatchObject({ kind: 'navigate', label: '/contests/1' });
  expect(JSON.stringify(steps)).not.toContain('secret words');

  // Left out, the picture is not sent.
  await expect(dialog).toHaveCount(0);
  await openReport();
  await expect(preview).toBeVisible();
  await dialog.getByLabel('Attach a screenshot of this page').click();
  await expect(preview).toHaveCount(0);
  await dialog.getByLabel("What's happening?").fill('again');
  await dialog.getByRole('button', { name: 'Send' }).click();
  await expect.poll(() => sent.length).toBe(2);
  expect(sent[1]!.screenshot).toBeNull();
});

// The code editor defines about two thousand CSS custom properties on the
// page's root, and every element inherits them. The picture copies none of
// them: copying each onto every element froze the page for seconds when a
// contestant opened Get help.
test("taking the picture does not copy the page's custom properties", async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'the sidebar is the same');
  await mockApi(page, 'contestant');
  await page.goto('/contests/1');
  await page.getByRole('button', { name: 'Get help' }).waitFor();
  await page.evaluate(() => {
    const root = document.documentElement;
    for (let i = 0; i < 2000; i++) {
      root.style.setProperty(`--editor-color-${i}`, '#123456');
    }
    const writes = { custom: 0, all: 0 };
    (window as unknown as { writes: typeof writes }).writes = writes;
    const setProperty = CSSStyleDeclaration.prototype.setProperty;
    CSSStyleDeclaration.prototype.setProperty = function (name, ...rest) {
      writes.all++;
      if (name.startsWith('--')) writes.custom++;
      return setProperty.call(this, name, ...rest);
    };
  });
  await page.getByRole('button', { name: 'Get help' }).click();
  const dialog = page.getByRole('dialog', {
    name: 'Report a technical problem',
  });
  await expect(
    dialog.getByRole('img', { name: 'Screenshot of the page' }),
  ).toBeVisible();
  const writes = await page.evaluate(
    () =>
      (window as unknown as { writes: { custom: number; all: number } }).writes,
  );
  expect(writes.all).toBeGreaterThan(0);
  expect(writes.custom).toBe(0);
});

// Scrolled far down a long statement, the picture shows the part of it in
// view: the page is drawn at its full length, not cut off at the window's
// height and then moved out of the picture.
test('the picture of a scrolled page shows what is in view', async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'the sidebar is the same');
  await mockApi(page, 'contestant');
  const content = Array.from(
    { length: 120 },
    (_, i) => `Paragraph ${i} of a long statement.`,
  ).join('\n\n');
  await page.route('**/api/v1/contests/1/problems/1', (route) =>
    route.fulfill({ json: { ...problem(1), content } }),
  );
  await page.goto('/contests/1/problems/1');
  // The statement can be drawn again while the page settles, which takes
  // the paragraph out of the document mid-scroll, so the scroll is tried
  // until it holds.
  await expect(async () => {
    await page
      .getByText('Paragraph 100 of')
      .scrollIntoViewIfNeeded({ timeout: 2000 });
    expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(1000);
  }).toPass();
  await page.getByRole('button', { name: 'Get help' }).click();
  const preview = page
    .getByRole('dialog', { name: 'Report a technical problem' })
    .getByRole('img', { name: 'Screenshot of the page' });
  await expect(preview).toBeVisible();
  // Text shows as dark pixels in the statement's part of the picture,
  // right of the sidebar.
  const dark = await preview.evaluate((img: HTMLImageElement) => {
    const canvas = document.createElement('canvas');
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    const ctx = canvas.getContext('2d')!;
    ctx.drawImage(img, 0, 0);
    const x = Math.round(canvas.width * 0.3);
    const { data } = ctx.getImageData(x, 0, canvas.width - x, canvas.height);
    let count = 0;
    for (let i = 0; i < data.length; i += 4) {
      if (data[i]! + data[i + 1]! + data[i + 2]! < 300) count++;
    }
    return count;
  });
  expect(dark).toBeGreaterThan(1000);
});

// Staff read the steps and see the picture in the issue's details.
test("an issue's details show the steps and the screenshot", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/system/client-issues?*', (route) =>
    route.fulfill({
      json: {
        issues: [
          {
            id: 7,
            kind: 'report',
            summary: 'Submitting does nothing',
            detail: {
              page: '/contests/1/problems/2',
              steps: [
                {
                  kind: 'navigate',
                  label: '/contests/1/problems/2',
                  secs_ago: 40,
                },
                { kind: 'editor', label: '', secs_ago: 30 },
                { kind: 'click', label: 'Submit', secs_ago: 12 },
                {
                  kind: 'request_failed',
                  label: 'POST /contests/:id/submissions',
                  status: 503,
                  times: 3,
                  secs_ago: 10,
                },
              ],
            },
            occurrences: 1,
            client_addr: '10.0.0.4',
            first_at: '2026-06-01T09:59:00Z',
            last_at: '2026-06-01T09:59:00Z',
            resolved_at: null,
            resolved_by: null,
            user: { id: 2, username: 'alice', display_name: 'Alice' },
            contest_id: 1,
            contest_title: 'Spring Cup',
            has_screenshot: true,
            last_submission: null,
          },
        ],
        kinds: [{ kind: 'report', users: 1, issues: 1 }],
        pagination: { page: 1, per_page: 50, total: 1, total_pages: 1 },
      },
    }),
  );
  // A 1x1 PNG.
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
    'base64',
  );
  await page.route(
    '**/api/v1/admin/system/client-issues/7/screenshot',
    (route) => route.fulfill({ contentType: 'image/png', body: png }),
  );
  await page.goto('/admin/system?tab=issues');
  await page.getByRole('button', { name: "Details of Alice's issue" }).click();
  await expect(page.getByText('Clicked into the code editor')).toBeVisible();
  await expect(
    page.getByText('POST /contests/:id/submissions failed (503) ×3'),
  ).toBeVisible();
  await expect(page.getByRole('img', { name: 'Screenshot' })).toBeVisible();
});

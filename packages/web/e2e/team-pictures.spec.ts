import { expect, type Request, test } from '@playwright/test';

import { mockApi, NOW, pageOf } from './api';

/** A 1x1 PNG, the smallest picture a browser draws. */
const PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
  'base64',
);
const LOGO = 'a'.repeat(64);

const people = Array.from({ length: 3 }, (_, i) => ({
  user_id: 100 + i,
  username: `team_${i}`,
  display_name: `Team ${i}`,
  is_deleted: false,
  registered_at: new Date(NOW - i * 60_000).toISOString(),
  start_offset_seconds: 0,
  organization: i < 2 ? 'Tsinghua University' : null,
  logo_hash: i === 0 ? LOGO : null,
  photo_hash: null,
}));

/** The fields of a multipart upload, by name. */
function fields(request: Request) {
  const body = request.postDataBuffer()?.toString('latin1') ?? '';
  const found: Record<string, string[]> = {};
  for (const [, name, value] of body.matchAll(
    /name="([^"]+)"\r\n\r\n([^\r]*)\r\n/g,
  ))
    (found[name!] ??= []).push(value!);
  return found;
}

test.beforeEach(async ({ page }) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/participants', (route) =>
    route.fulfill({ json: people }),
  );
  await page.route('**/api/v1/contests/1/participants/roster?**', (route) =>
    route.fulfill({ json: pageOf(people, new URL(route.request().url())) }),
  );
  await page.route(`**/api/v1/contests/1/team-images/${LOGO}`, (route) =>
    route.fulfill({ body: PNG, contentType: 'image/png' }),
  );
});

test('a team’s logo shows in the list, and its photo is uploaded and its logo removed from there', async ({
  page,
}) => {
  const uploads: Record<string, string[]>[] = [];
  const removed: string[] = [];
  await page.route('**/api/v1/contests/1/participants/images', (route) => {
    uploads.push(fields(route.request()));
    return route.fulfill({
      json: { hash: 'b'.repeat(64), updated: 1, not_enrolled: [] },
    });
  });
  await page.route(
    '**/api/v1/contests/1/participants/100/images/logo',
    (route) => {
      removed.push(route.request().method());
      return route.fulfill({ json: { ...people[0], logo_hash: null } });
    },
  );

  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  const edit = dialog.getByRole('button', { name: 'Pictures of team_0' });
  await expect(edit.locator('img')).toBeVisible();
  await edit.click();

  await page
    .getByRole('group', { name: 'Photo' })
    .getByLabel('Choose a Photo file')
    .setInputFiles({ name: 'me.png', mimeType: 'image/png', buffer: PNG });
  await expect.poll(() => uploads.length).toBe(1);
  expect(uploads[0]).toMatchObject({ kind: ['photo'], user_id: ['100'] });

  // The list reloads with the new picture; the editor opens again for more.
  if (!(await page.getByRole('group', { name: 'Logo' }).isVisible()))
    await edit.click();

  await page
    .getByRole('group', { name: 'Logo' })
    .getByRole('button', { name: 'Remove' })
    .click();
  await expect.poll(() => removed).toEqual(['DELETE']);
});

test('logos named after a school go to every team of it, and a name no one has is shown, not sent', async ({
  page,
}) => {
  const uploads: Record<string, string[]>[] = [];
  await page.route('**/api/v1/contests/1/participants/images', (route) => {
    uploads.push(fields(route.request()));
    return route.fulfill({
      json: { hash: 'c'.repeat(64), updated: 2, not_enrolled: [] },
    });
  });

  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Logos and photos' }).click();
  await expect(
    dialog.getByRole('heading', { name: 'Logos and photos' }),
  ).toBeVisible();
  await dialog.getByLabel('Choose files').setInputFiles([
    { name: 'tsinghua university.png', mimeType: 'image/png', buffer: PNG },
    { name: 'Nowhere.png', mimeType: 'image/png', buffer: PNG },
  ]);
  const rows = dialog.getByRole('listitem');
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText('Tsinghua University · 2 teams');
  await expect(rows.last()).toContainText('No school or team by this name');
  // Before anything is sent, each row says what will happen to its file.
  await expect(rows.first()).toContainText('Will upload');
  await expect(rows.last()).toContainText('Skipped');
  await expect(rows.first().locator('img')).toBeVisible();
  await expect(dialog.getByTestId('pictures-summary')).toHaveText(
    '1 will upload, 1 skipped',
  );

  await dialog.getByRole('button', { name: 'Upload 1 picture' }).click();
  await expect(rows.first()).toContainText('Uploaded');
  expect(uploads).toEqual([{ kind: ['logo'], user_id: ['100', '101'] }]);
});

test('a failed upload is sent again alone, and the rest stay done', async ({
  page,
}) => {
  const uploads: string[][] = [];
  let failNext = true;
  await page.route('**/api/v1/contests/1/participants/images', (route) => {
    const sent = fields(route.request()).user_id ?? [];
    uploads.push(sent);
    if (sent.includes('102') && failNext) {
      failNext = false;
      return route.fulfill({
        status: 503,
        headers: { 'retry-after': '1' },
        json: { code: 'STORAGE_UNAVAILABLE', message: 'down' },
      });
    }
    return route.fulfill({
      json: { hash: 'c'.repeat(64), updated: sent.length, not_enrolled: [] },
    });
  });

  await page.goto('/contests/1?manage=participants');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Logos and photos' }).click();
  await dialog.getByLabel('Choose files').setInputFiles([
    { name: 'tsinghua university.png', mimeType: 'image/png', buffer: PNG },
    { name: 'team_2.png', mimeType: 'image/png', buffer: PNG },
  ]);
  const rows = dialog.getByRole('listitem');
  await dialog.getByRole('button', { name: 'Upload 2 pictures' }).click();
  await expect(dialog.getByTestId('pictures-summary')).toHaveText(
    '1 uploaded, 1 failed, 0 skipped',
  );
  await expect(rows.first()).toContainText('Uploaded');
  await dialog.getByRole('button', { name: 'Retry 1 failed' }).click();
  await expect(rows.last()).toContainText('Uploaded');
  await expect(dialog.getByTestId('pictures-summary')).toHaveText(
    '2 uploaded, 0 failed, 0 skipped',
  );
  // Only the failed file went up again.
  expect(uploads.map((ids) => ids.join()).sort()).toEqual([
    '100,101',
    '102',
    '102',
  ]);
  await expect(
    dialog.getByRole('button', { name: 'Retry failed' }),
  ).toBeDisabled();
});

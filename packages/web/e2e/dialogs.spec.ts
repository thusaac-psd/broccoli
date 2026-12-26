import { expect, test } from '@playwright/test';

import { mockApi, problem } from './api';
import plugin from './fixture-plugin.json' with { type: 'json' };

// A dialog belongs to the page it opened on: moving to another page closes
// it, so it never covers the page it led to.
test('the session-ended prompt closes once it has led to the sign-in page', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  await page.route('**/api/v1/auth/refresh', (route) =>
    route.fulfill({
      status: 401,
      json: { code: 'TOKEN_INVALID', message: '' },
    }),
  );
  await page.goto('/contests/1');
  const prompt = page.getByRole('dialog', { name: 'Your session has ended' });
  await expect(prompt).toBeVisible();

  await prompt.getByRole('button', { name: 'Sign in' }).click();
  await expect(page).toHaveURL(/\/login\?next=/);
  await expect(prompt).toHaveCount(0);
  await page.getByLabel('Username').fill('alice');
});

// Choosing an archive is a new choice every time, the same file included,
// and a publish refused because the plugin changed meanwhile drops the
// summary it no longer matches.
test('the upload dialog inspects the same archive again, and drops a summary a conflict outdated', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  let inspections = 0;
  await page.route('**/api/v1/admin/plugins/upload/inspect', (route) => {
    inspections += 1;
    if (inspections === 1) {
      return route.fulfill({
        status: 422,
        json: { code: 'PLUGIN_LOAD_FAILED', message: 'bad manifest' },
      });
    }
    return route.fulfill({
      json: {
        id: 'demo',
        name: 'Demo',
        version: '1.0.0',
        description: null,
        size_bytes: 2048,
        archive_hash: 'abc123',
        current: null,
        has_server: true,
        has_web: false,
        permissions: [],
        sql_read: [],
        incompatible_configs: [],
      },
    });
  });
  await page.route('**/api/v1/admin/plugins/upload', (route) =>
    route.request().method() === 'POST'
      ? route.fulfill({
          status: 409,
          json: { code: 'CONFLICT', message: 'the plugin changed' },
        })
      : route.fallback(),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: 'Upload plugin' }).click();
  const dialog = page.getByRole('dialog', { name: 'Upload a plugin' });
  const archive = {
    name: 'demo.tar.gz',
    mimeType: 'application/gzip',
    buffer: Buffer.from('not really an archive'),
  };
  const input = dialog.getByTestId('plugin-archive-input');

  await input.setInputFiles(archive);
  await expect(
    dialog.getByText('The plugin could not be loaded.', { exact: false }),
  ).toBeVisible();
  await input.setInputFiles(archive);
  await expect(dialog.getByTestId('plugin-archive-summary')).toBeVisible();
  expect(inspections).toBe(2);

  await dialog.getByRole('button', { name: 'Publish' }).click();
  await expect(dialog.getByTestId('plugin-archive-summary')).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: 'Publish' })).toBeDisabled();
});

// A language pack for a locale an enabled pack already provides cannot be
// published, so the summary names the pack that holds the locale and the
// dialog does not offer to publish.
test("the upload dialog names the pack that already provides a language pack's locale", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/plugins/upload/inspect', (route) =>
    route.fulfill({
      json: {
        id: 'broccoli-en-gb',
        name: 'English (UK)',
        version: '1.0.0',
        description: null,
        size_bytes: 2048,
        archive_hash: 'abc123',
        current: null,
        has_server: false,
        has_web: false,
        permissions: [],
        sql_read: [],
        incompatible_configs: [],
        language_pack_taken: { locale: 'en', plugin_id: 'english-pack' },
      },
    }),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: 'Upload plugin' }).click();
  const dialog = page.getByRole('dialog', { name: 'Upload a plugin' });
  await dialog.getByTestId('plugin-archive-input').setInputFiles({
    name: 'en-gb.tar.gz',
    mimeType: 'application/gzip',
    buffer: Buffer.from('not really an archive'),
  });
  await expect(dialog.getByTestId('plugin-language-pack-taken')).toHaveText(
    'This language pack provides en, which the enabled pack english-pack already provides. Disable english-pack to publish this one.',
  );
  await expect(dialog.getByRole('button', { name: 'Publish' })).toBeDisabled();
});

// What an archive would break is said before it is published: each stored
// config its version refuses, by where it is set, and that publishing turns
// a disabled plugin on.
test('the upload dialog lists the configs the version refuses, and that it turns the plugin on', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const json_schema = {
    type: 'object',
    title: 'Sample settings',
    properties: { max_pages: { type: 'integer', title: 'Max pages' } },
  };
  const refused = {
    plugin_id: 'sample-plugin',
    namespace: 'sample-plugin',
    json_schema,
    errors: [
      {
        path: 'max_pages',
        kind: 'max',
        limit: 5,
        message: 'must be at most 5',
      },
    ],
  };
  await page.route('**/api/v1/admin/plugins/upload/inspect', (route) =>
    route.fulfill({
      json: {
        id: 'sample-plugin',
        name: 'Sample',
        version: '2.0.0',
        description: null,
        size_bytes: 2048,
        archive_hash: 'abc123',
        current: { source: 'bundle', version: '1.0.0', enabled: false },
        has_server: true,
        has_web: false,
        permissions: [],
        sql_read: [],
        incompatible_configs: [
          { ...refused, scope: 'plugin', ref_id: 'sample-plugin' },
          {
            ...refused,
            scope: 'contest',
            ref_id: '1',
            contest_id: 1,
            contest_title: 'Spring Cup',
          },
          {
            ...refused,
            scope: 'contest_problem',
            ref_id: '1:3',
            contest_id: 1,
            contest_title: 'Spring Cup',
            problem_id: 3,
            label: 'B',
          },
          { ...refused, scope: 'problem', ref_id: '3', problem_id: 3 },
        ],
      },
    }),
  );
  await page.route('**/api/v1/problems/3', (route) =>
    route.fulfill({ json: { ...problem(3), title: 'Matrix' } }),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: 'Upload plugin' }).click();
  const dialog = page.getByRole('dialog', { name: 'Upload a plugin' });
  await dialog.getByTestId('plugin-archive-input').setInputFiles({
    name: 'sample.tar.gz',
    mimeType: 'application/gzip',
    buffer: Buffer.from('not really an archive'),
  });
  const list = dialog.getByTestId('plugin-incompatible-configs');
  await expect(list).toContainText('4 saved configurations');
  for (const place of [
    'Sample settings site-wide',
    'Sample settings in Spring Cup',
    'Sample settings for problem B in Spring Cup',
    'Sample settings for problem Matrix',
  ]) {
    await expect(list).toContainText(place);
  }
  await expect(list.getByText('Max pages').first()).toBeVisible();
  await expect(dialog.getByTestId('plugin-upload-enables')).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Publish' })).toBeEnabled();
});

// With no bundled copy to go back to, removing an upload takes the plugin
// from the contests running in its format, so it says which first.
test('removing the only copy of a plugin names the running contests it breaks', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const uploaded = {
    ...plugin,
    source: { kind: 'upload', archive_hash: 'abc123', bundled: false },
  };
  await page.route('**/api/v1/admin/plugins/sample-plugin', (route) =>
    route.fulfill({
      json: { ...uploaded, server: null, web: null, translations: [] },
    }),
  );
  await page.route(
    '**/api/v1/admin/plugins/sample-plugin/dependents',
    (route) =>
      route.fulfill({
        json: {
          running_contests: [
            {
              id: 1,
              title: 'Spring Cup',
              contest_type: 'sample',
              end_time: '2026-06-01T12:00:00Z',
            },
          ],
        },
      }),
  );
  const removals: (string | null)[] = [];
  await page.route('**/api/v1/admin/plugins/sample-plugin/upload*', (route) => {
    removals.push(new URL(route.request().url()).searchParams.get('expect'));
    return route.fulfill({ json: { outcome: 'removed', message: '' } });
  });
  await page.goto('/admin/plugins?plugin=sample-plugin');
  await page.getByRole('button', { name: 'Remove upload' }).click();
  const confirm = page.getByRole('dialog', {
    name: 'Remove the upload of sample-plugin?',
  });
  await expect(confirm).toContainText('Spring Cup');
  await expect(confirm).toContainText('Its settings and data are kept');
  expect(removals).toEqual([]);
  await confirm.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect.poll(() => removals).toEqual(['removed']);
});

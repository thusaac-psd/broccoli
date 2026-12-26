import { expect, type Page, test } from '@playwright/test';

import { mockApi, RUNNING } from './api';
import plugin from './fixture-plugin.json' with { type: 'json' };

// A field left at its default shows that default as its placeholder, for a
// number as for any other kind of field.
test('a field at its default shows the default as its placeholder', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const schema = {
    type: 'object',
    properties: {
      max_pages: { type: 'integer', title: 'Max pages', default: 10 },
      ratio: { type: 'number', title: 'Ratio', default: 0.25 },
      banner: { type: 'string', title: 'Banner', default: 'Welcome' },
    },
  };
  await page.route('**/api/v1/admin/plugins', (route) =>
    route.fulfill({
      json: [
        {
          ...plugin,
          config_schemas: [
            {
              namespace: 'sample-plugin',
              description: 'Code printing settings',
              scopes: ['plugin'],
              json_schema: schema,
            },
          ],
        },
      ],
    }),
  );
  await page.route('**/api/v1/admin/plugins/sample-plugin/config', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: 'Configure' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.locator('#cfg-max_pages')).toHaveAttribute(
    'placeholder',
    '10',
  );
  await expect(dialog.locator('#cfg-ratio')).toHaveAttribute(
    'placeholder',
    '0.25',
  );
  await expect(dialog.locator('#cfg-banner')).toHaveAttribute(
    'placeholder',
    'Welcome',
  );
});

// The dialog names a namespace's tab by its short title (its id when it has
// none), with its description below, and each array item by its key field,
// or its number while it has none, never by the array's own title.
test('config tabs and array items read as names, not ids', async ({ page }) => {
  // The plugin's pack names its namespace and its array in Chinese.
  await mockApi(page, 'admin', {
    translations: {
      'zh-CN': {
        'config.sample-plugin.sample-plugin.title': '设置',
        'config.sample-plugin.sample-plugin.description': '示例插件设置',
        'config.sample-plugin.sample-plugin.stations.title': '工作站',
      },
    },
  });
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  const stations = {
    type: 'object',
    title: 'Stations',
    properties: {
      stations: {
        type: 'array',
        title: 'Print stations',
        description: 'Each entry authorizes one print station.',
        'x-key': 'name',
        items: {
          type: 'object',
          properties: { name: { type: 'string', title: 'Station name' } },
        },
      },
    },
  };
  await page.route('**/api/v1/admin/plugins', (route) =>
    route.fulfill({
      json: [
        {
          ...plugin,
          config_schemas: [
            {
              namespace: 'sample-plugin',
              description: 'Code printing settings',
              scopes: ['plugin'],
              json_schema: stations,
            },
            {
              namespace: 'other',
              description: 'Other settings',
              scopes: ['plugin'],
              json_schema: { type: 'object', properties: {} },
            },
          ],
        },
      ],
    }),
  );
  await page.route('**/api/v1/admin/plugins/sample-plugin/config', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'sample-plugin',
          namespace: 'sample-plugin',
          config: { stations: [{ name: 'desk' }, { name: '' }] },
          config_withheld: false,
          position: 0,
          updated_at: '2026-01-01T00:00:00Z',
        },
      ],
    }),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: '配置' }).click();
  const dialog = page.getByRole('dialog');
  // The tab reads the title in the plugin's pack, its schema's title else.
  await expect(
    dialog.getByRole('tab', { name: '设置', exact: true }),
  ).toBeVisible();
  await expect(
    dialog.getByRole('tab', { name: 'other', exact: true }),
  ).toBeVisible();
  await expect(dialog.getByRole('tab', { name: '示例插件设置' })).toHaveCount(
    0,
  );
  await expect(dialog.getByText('示例插件设置')).toBeVisible();
  // Each item is named by its key field, or its number while that is empty.
  await expect(
    dialog.getByRole('button', { name: '删除 desk', exact: true }),
  ).toBeVisible();
  await expect(
    dialog.getByRole('button', { name: '删除 第 2 项', exact: true }),
  ).toBeVisible();
  await expect(dialog.getByText('工作站', { exact: true })).toHaveCount(1);
});

// A boolean left at its default shows that default on its switch, never as
// a raw true or false.
test('an unset boolean shows its default on its switch', async ({ page }) => {
  await mockApi(page, 'admin');
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  await page.route('**/api/v1/admin/plugins', (route) =>
    route.fulfill({
      json: [
        {
          ...plugin,
          config_schemas: [
            {
              namespace: 'sample-plugin',
              description: 'Code printing settings',
              scopes: ['plugin'],
              json_schema: {
                type: 'object',
                properties: {
                  require_approval: {
                    type: 'boolean',
                    title: 'Require approval',
                    default: false,
                  },
                },
              },
            },
          ],
        },
      ],
    }),
  );
  await page.route('**/api/v1/admin/plugins/sample-plugin/config', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: '配置' }).click();
  const dialog = page.getByRole('dialog');
  await expect(
    dialog.getByRole('switch', { name: 'Require approval' }),
  ).not.toBeChecked();
  await expect(dialog.getByText('false')).toHaveCount(0);
});

// An enum's options, and its default, read as their titles, never as their
// raw values.
test('enum options read as their titles', async ({ page }) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/plugins', (route) =>
    route.fulfill({
      json: [
        {
          ...plugin,
          config_schemas: [
            {
              namespace: 'sample-plugin',
              description: 'Code printing settings',
              scopes: ['plugin'],
              json_schema: {
                type: 'object',
                properties: {
                  mode: {
                    type: 'string',
                    title: 'Mode',
                    enum: ['redirect', 'fifo_args'],
                    'x-enum-titles': [
                      'Standard input and output',
                      'FIFO paths as arguments',
                    ],
                    default: 'redirect',
                  },
                },
              },
            },
          ],
        },
      ],
    }),
  );
  await page.route('**/api/v1/admin/plugins/sample-plugin/config', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: 'Configure' }).click();
  const select = page.getByRole('dialog').locator('#cfg-mode');
  // Unset, it shows its default by title.
  await expect(select).toHaveText('Standard input and output');
  await select.click();
  await expect(page.getByRole('option')).toHaveText([
    'Standard input and output',
    'FIFO paths as arguments',
  ]);
  await expect(page.getByRole('option', { name: 'redirect' })).toHaveCount(0);
});

// A plugin this server does not serve keeps its place in a resource's
// settings, saying why in place of its form, rather than vanishing.
test('a plugin this server does not serve says why in place of its settings', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/config', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'sample-plugin',
          namespace: 'sample-plugin',
          config: null,
          config_withheld: true,
          unavailable: 'PLUGIN_NOT_LOADED_HERE',
          position: 0,
          updated_at: '2026-01-01T00:00:00Z',
        },
      ],
    }),
  );
  await page.goto('/contests');
  await page
    .getByRole('row', { name: /Spring Training Contest 2026/ })
    .getByRole('button', { name: 'Actions' })
    .click();
  await page.getByRole('menuitem', { name: 'Contest settings' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('tab', { name: 'sample-plugin' }).click();
  const notice = dialog.getByRole('status');
  await expect(notice).toContainText('sample-plugin');
  await expect(notice).not.toContainText('PLUGIN_NOT_LOADED_HERE');
});

// A contest's own details and every plugin's settings for it are one page:
// it opens on the details, and saving them keeps the page open.
test("a contest's settings open on its details, beside its plugins' settings", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/config', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'sample-plugin',
          namespace: 'sample-plugin',
          config: null,
          config_withheld: true,
          unavailable: 'PLUGIN_NOT_LOADED_HERE',
          position: 0,
          updated_at: '2026-01-01T00:00:00Z',
        },
      ],
    }),
  );
  const saves: unknown[] = [];
  await page.route('**/api/v1/contests/1', async (route) => {
    if (route.request().method() !== 'PATCH') return route.fallback();
    saves.push(route.request().postDataJSON());
    return route.fulfill({ json: RUNNING });
  });
  await page.goto('/contests/1');
  await page
    .getByRole('button', { name: 'Contest settings', exact: true })
    .click();
  const dialog = page.getByRole('dialog', { name: 'Contest settings' });
  await expect(dialog.getByRole('tab', { name: 'Details' })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await expect(
    dialog.getByRole('tab', { name: 'sample-plugin' }),
  ).toBeVisible();
  const original = await dialog.getByLabel('Title').inputValue();
  await dialog.getByLabel('Title').fill('Renamed');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves).toEqual([{ title: 'Renamed' }]);
  await expect(dialog).toBeVisible();

  // The page stays open, so a second save is measured against the first:
  // putting the title back sends it, rather than nothing.
  await dialog.getByLabel('Title').fill(original);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect
    .poll(() => saves)
    .toEqual([{ title: 'Renamed' }, { title: original }]);
});

// A plugin is switched on for every problem and contest from its own
// settings, even one with no plugin-wide settings: on or off, where off
// removes the record, as plugin-wide there is nothing above to follow.
test('a plugin is switched on everywhere from its settings', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/admin/plugins', (route) =>
    route.fulfill({ json: [{ ...plugin, config_schemas: [] }] }),
  );
  const switches: unknown[] = [];
  let enabled: boolean | null = false;
  await page.route(
    '**/api/v1/admin/plugins/sample-plugin/enablement',
    (route) => {
      if (route.request().method() === 'PUT') {
        const body = route.request().postDataJSON() as {
          enabled: boolean | null;
        };
        switches.push(body);
        enabled = body.enabled;
      }
      return route.fulfill({ json: { plugin_id: 'sample-plugin', enabled } });
    },
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: 'Configure' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('No settings at this level.')).toBeVisible();
  const status = dialog.getByRole('switch', {
    name: 'Default for problems and contests',
  });
  // An off record reads as off, like no record.
  await expect(status).not.toBeChecked();
  await expect(status).toHaveAccessibleDescription(
    'Off unless a problem or contest turns it on',
  );
  await status.click();
  await expect.poll(() => switches).toEqual([{ enabled: true }]);
  await expect(status).toBeChecked();
  await expect(status).toHaveAccessibleDescription(
    'On everywhere unless a problem or contest turns it off',
  );
  await status.click();
  await expect
    .poll(() => switches)
    .toEqual([{ enabled: true }, { enabled: null }]);
});

test("a plugin's settings can be filled in before it is enabled", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const schema = {
    type: 'object',
    properties: { max_pages: { type: 'integer', title: 'Max pages' } },
  };
  await page.route('**/api/v1/admin/plugins', (route) =>
    route.fulfill({
      json: [
        {
          ...plugin,
          enabled: false,
          config_schemas: [
            {
              namespace: 'sample-plugin',
              description: 'Code printing settings',
              scopes: ['plugin'],
              json_schema: schema,
            },
          ],
        },
      ],
    }),
  );
  await page.route('**/api/v1/admin/plugins/sample-plugin/config', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: 'Configure' }).click();
  await expect(
    page.getByRole('dialog').locator('#cfg-max_pages'),
  ).toBeVisible();
});

test("a contest's results are made public from its details, with the link to hand out", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const saves: unknown[] = [];
  await page.route('**/api/v1/contests/1', async (route) => {
    if (route.request().method() !== 'PATCH') return route.fallback();
    saves.push(route.request().postDataJSON());
    return route.fulfill({ json: RUNNING });
  });
  await page.goto('/contests/1?manage=settings');
  const dialog = page.getByRole('dialog', { name: 'Contest settings' });
  await expect(dialog.getByLabel('Public ranking link')).toHaveCount(0);
  await dialog.getByRole('switch', { name: 'Public results' }).click();
  await expect(dialog.getByLabel('Public ranking link')).toHaveValue(
    /\/public\/contests\/1\/ranking$/,
  );
  await expect(dialog.getByRole('link', { name: 'Open' })).toHaveAttribute(
    'href',
    '/public/contests/1/ranking',
  );
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves).toEqual([{ public_results: true }]);
});

const NAMESPACES = ['first', 'second'];

/** Opens the plugin's settings: two namespaces, one integer field in each. */
async function openTwoNamespaces(page: Page) {
  await page.route('**/api/v1/admin/plugins', (route) =>
    route.fulfill({
      json: [
        {
          ...plugin,
          config_schemas: NAMESPACES.map((namespace) => ({
            namespace,
            description: `${namespace} settings`,
            scopes: ['plugin'],
            json_schema: {
              type: 'object',
              properties: {
                max_pages: {
                  type: 'integer',
                  title: 'Max pages',
                  maximum: 100,
                },
              },
            },
          })),
        },
      ],
    }),
  );
  await page.route('**/api/v1/admin/plugins/sample-plugin/config', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: 'Configure' }).click();
}

// Leaving a form with edits not saved asks first, whether for another
// namespace or by closing the sheet; one without edits just goes.
test('unsaved settings are not dropped without asking', async ({ page }) => {
  await mockApi(page, 'admin');
  await openTwoNamespaces(page);
  const sheet = page.getByRole('dialog', { name: /^Configuration/ });
  const ask = page.getByRole('dialog', { name: 'Leave without saving?' });
  const field = sheet.locator('#cfg-max_pages');

  await sheet.getByRole('tab', { name: 'second' }).click();
  await expect(sheet.getByText('second settings')).toBeVisible();
  await expect(ask).toHaveCount(0);

  await field.fill('7');
  await sheet.getByRole('tab', { name: 'first' }).click();
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(field).toHaveValue('7');
  await page.keyboard.press('Escape');
  await expect(ask).toBeVisible();
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(field).toHaveValue('7');

  await sheet.getByRole('tab', { name: 'first' }).click();
  await ask.getByRole('button', { name: 'Leave' }).click();
  await expect(sheet.getByText('first settings')).toBeVisible();
  await expect(field).toHaveValue('');

  await field.fill('8');
  await sheet.getByRole('button', { name: 'Close' }).click();
  await ask.getByRole('button', { name: 'Leave' }).click();
  await expect(sheet).toHaveCount(0);
});

// A field a plugin draws itself shows no error of the form's, so the form
// says beside Save which fields stopped it.
test('a save the form refuses names the fields, a plugin-drawn one included', async ({
  page,
}) => {
  await page.route('**/assets/sample-plugin/index.js', (route) =>
    route.fulfill({
      contentType: 'text/javascript',
      body: `import { createElement } from 'react';
export const Editor = ({ onChange }) =>
  createElement('button', { type: 'button', onClick: () => onChange(500) }, 'Set 500');`,
    }),
  );
  await mockApi(page, 'admin', {
    pluginRoutes: [
      [
        'GET',
        /^\/plugins\/active$/,
        () => [
          {
            id: 'sample-plugin',
            name: 'sample-plugin',
            entry: '/assets/sample-plugin/index.js',
            components: { 'sample.editor': 'Editor' },
            slots: [
              {
                name: 'config.field.sample-plugin.first.max_pages',
                position: 'replace',
                component: 'sample.editor',
              },
            ],
            css: [],
            routes: [],
          },
        ],
      ],
    ],
  });
  await openTwoNamespaces(page);
  const sheet = page.getByRole('dialog');
  await sheet.getByRole('button', { name: 'Set 500' }).click();
  await sheet.getByRole('button', { name: 'Save' }).click();
  const refusal = sheet.getByRole('alert');
  await expect(refusal).toContainText('Not saved. Fix these fields first:');
  await expect(refusal).toContainText('Max pages');
});

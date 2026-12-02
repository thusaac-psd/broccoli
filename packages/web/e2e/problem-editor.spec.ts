import { expect, type Page, test } from '@playwright/test';

import { mockApi } from './api';

// A problem is set up on one page: what it still lacks, its statement, test
// data, judging files and the plugin settings judging reads, each value with
// the scope it comes from.

const LIMITS_SCHEMA = {
  type: 'object',
  title: 'Limits',
  properties: {
    stack_mb: { type: 'integer', title: 'Stack size', default: 64 },
    flags: { type: 'string', title: 'Compiler flags' },
    mode: {
      type: 'string',
      title: 'Mode',
      enum: ['fast', 'safe'],
      'x-enum-titles': ['Fast', 'Safe'],
    },
  },
};

const VIEW = {
  levels: { contest_problem: null, contest: null, problem: null, plugin: null },
  withheld: [],
};

async function mockSettings(page: Page, { enabled = true } = {}) {
  await page.route('**/api/v1/problems/1/config', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'compiler',
          namespace: 'limits',
          config: {},
          config_withheld: false,
          unavailable: null,
          enabled: null,
          position: 0,
          updated_at: null,
          json_schema: LIMITS_SCHEMA,
        },
        {
          plugin_id: 'zeta-tools',
          namespace: 'archive',
          config: null,
          config_withheld: true,
          unavailable: 'PLUGIN_NOT_LOADED_HERE',
          enabled: null,
          position: 0,
          updated_at: null,
        },
      ],
    }),
  );
  await page.route('**/api/v1/problems/1/config/cascade', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'compiler',
          namespace: 'limits',
          unavailable: null,
          effective: {
            ...VIEW,
            config: { stack_mb: 256, mode: 'safe' },
            source: 'problem',
            is_enabled: enabled,
            fields: { stack_mb: 'problem', mode: 'plugin', flags: 'default' },
          },
          inherited: {
            ...VIEW,
            config: { mode: 'safe' },
            source: 'plugin',
            is_enabled: true,
            fields: { mode: 'plugin', flags: 'default', stack_mb: 'default' },
          },
        },
      ],
    }),
  );
}

test("a problem's actions open its one-page editor", async ({ page }) => {
  await mockApi(page, 'admin');
  await mockSettings(page);
  await page.goto('/problems');
  await page
    .getByRole('row', { name: /Sum of Two Integers/ })
    .getByRole('button', { name: 'Actions' })
    .click();
  const menu = page.getByRole('menu');
  await expect(menu.getByRole('menuitem')).toHaveText([
    'Edit Problem',
    'Delete',
  ]);
  await menu.getByRole('menuitem', { name: 'Edit Problem' }).click();

  await expect(page).toHaveURL(/\/problems\/1\?tab=edit$/);
  const sections = page.getByRole('navigation', { name: 'Problem sections' });
  await expect(sections.getByRole('link')).toHaveText([
    'Statement and limits',
    'Attachments',
    'Test Cases',
    'Judging files',
    'Plugin settings',
  ]);
  for (const name of [
    'Statement and limits',
    'Attachments',
    'Test Cases',
    'Judging files',
    'Plugin settings',
  ]) {
    await expect(page.getByRole('region', { name })).toBeVisible();
  }
  await expect(
    page.getByRole('heading', { name: 'Grader and header files' }),
  ).toBeVisible();
});

test("the editor's sections sit in its header, follow the scroll and say what needs work", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockSettings(page);
  await page.route('**/api/v1/problems/1/readiness', (route) =>
    route.fulfill({
      json: {
        problem_id: 1,
        title: 'Sum of Two Integers',
        label: null,
        ready: false,
        issues: [{ code: 'no_test_cases' }],
        config_issues: [],
      },
    }),
  );
  await page.goto('/problems/1?tab=edit');

  // The nav is part of the editor's own header, beside the way back, so it
  // stays put while the sections scroll under it.
  const header = page.getByRole('region', { name: 'Edit problem' });
  await expect(
    header.getByRole('button', { name: 'Description' }),
  ).toBeVisible();
  const sections = header.getByRole('navigation', {
    name: 'Problem sections',
  });
  await expect(sections.getByRole('link')).toHaveText([
    'Statement and limits',
    'Attachments',
    'Test Cases, needs attention',
    'Judging files',
    'Plugin settings',
  ]);
  const current = sections.locator('[aria-current="location"]');
  await expect(current).toHaveText('Statement and limits');

  await sections.getByRole('link', { name: /Test Cases/ }).click();
  await expect(page).toHaveURL(/tab=edit#tests$/);
  await expect(current).toHaveText('Test Cases, needs attention');
  await expect(header).toBeInViewport();
  await expect(
    page.getByRole('region', { name: 'Test Cases' }),
  ).toBeInViewport();

  // Each thing the problem lacks leads to where it is fixed.
  await page.getByRole('link', { name: 'Fix in Test Cases' }).click();
  await expect(current).toHaveText('Test Cases, needs attention');

  // A link to a section opens the editor there.
  await page.goto('/problems/1?tab=edit#settings');
  await expect(current).toHaveText('Plugin settings');
  await expect(
    page.getByRole('region', { name: 'Plugin settings' }),
  ).toBeInViewport();
});

test('the editor shows each setting judging reads and where it comes from', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockSettings(page);
  await page.goto('/problems/1?tab=edit');

  const limits = page.getByRole('region', { name: 'compiler › Limits' });
  await expect(limits.getByRole('row')).toHaveText([
    'SettingValueComes from',
    'Stack size256Problem',
    'Compiler flags—Default',
    'ModeSafeServer-wide',
  ]);
  await expect(limits.getByText('Not running for this problem')).toHaveCount(0);

  // A plugin this server does not serve says why, naming it.
  const unserved = page.getByRole('region', { name: 'zeta-tools › archive' });
  await expect(unserved.getByRole('status')).toContainText('zeta-tools');
  await expect(unserved).not.toContainText('PLUGIN_NOT_LOADED_HERE');

  await page.getByRole('button', { name: 'Edit settings' }).click();
  await expect(
    page.getByRole('dialog', { name: /Configuration: Sum of Two Integers/ }),
  ).toBeVisible();
});

test('a plugin switched off for the problem says so', async ({ page }) => {
  await mockApi(page, 'admin');
  await mockSettings(page, { enabled: false });
  await page.goto('/problems/1?tab=edit');
  await expect(
    page
      .getByRole('region', { name: 'compiler › Limits' })
      .getByText('Not running for this problem'),
  ).toBeVisible();
});

test('saving stays on the editor and the next save sends only what changed since', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockSettings(page);
  const saves: unknown[] = [];
  await page.route('**/api/v1/problems/1', (route) => {
    if (route.request().method() !== 'PATCH') return route.fallback();
    saves.push(route.request().postDataJSON());
    return route.fulfill({ json: {} });
  });
  await page.goto('/problems/1?tab=edit');

  const title = page.getByLabel('Title');
  await expect(title).toHaveValue('Sum of Two Integers');
  await title.fill('Renamed');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => saves).toEqual([{ title: 'Renamed' }]);
  await expect(page).toHaveURL(/tab=edit/);

  await page.getByLabel('Time Limit').fill('2000');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect
    .poll(() => saves)
    .toEqual([{ title: 'Renamed' }, { time_limit: 2000 }]);
});

// A plugin with many settings, and a problem many plugins configure, still
// read at a glance: each config shows its first fields, and a filter finds a
// config by its name.
test('many settings stay short and findable', async ({ page }) => {
  await mockApi(page, 'admin');
  const fields = Object.fromEntries(
    Array.from({ length: 14 }, (_, i) => [
      `f${i + 1}`,
      { type: 'integer', title: `Field ${i + 1}`, default: i },
    ]),
  );
  const namespaces = Array.from({ length: 8 }, (_, i) => ({
    plugin_id: `tool-${i + 1}`,
    namespace: 'opts',
    schema: { type: 'object', title: `Options ${i + 1}`, properties: fields },
  }));
  await page.route('**/api/v1/problems/1/config', (route) =>
    route.fulfill({
      json: namespaces.map((ns) => ({
        plugin_id: ns.plugin_id,
        namespace: ns.namespace,
        config: {},
        config_withheld: false,
        unavailable: null,
        enabled: null,
        position: 0,
        updated_at: null,
        json_schema: ns.schema,
      })),
    }),
  );
  await page.route('**/api/v1/problems/1/config/cascade', (route) =>
    route.fulfill({
      json: namespaces.map((ns) => ({
        plugin_id: ns.plugin_id,
        namespace: ns.namespace,
        unavailable: null,
        effective: {
          ...VIEW,
          config: {},
          source: 'default',
          is_enabled: true,
          fields: Object.fromEntries(
            Object.keys(fields).map((key) => [key, 'default']),
          ),
        },
        inherited: null,
      })),
    }),
  );
  await page.goto('/problems/1?tab=edit');

  const first = page.getByRole('region', { name: 'tool-1 › Options 1' });
  // The header row and the first eight fields.
  await expect(first.getByRole('row')).toHaveCount(9);
  await first.getByRole('button', { name: 'Show 6 more' }).click();
  await expect(first.getByRole('row')).toHaveCount(15);

  await page.getByRole('searchbox', { name: 'Filter settings' }).fill('tool-7');
  await expect(page.getByRole('region', { name: /› Options/ })).toHaveCount(1);
  await expect(
    page.getByRole('region', { name: 'tool-7 › Options 7' }),
  ).toBeVisible();
});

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

async function mockSettings(
  page: Page,
  { enabled = true, hooks = true, unused = false } = {},
) {
  await page.route('**/api/v1/problems/1/config', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'compiler',
          namespace: 'limits',
          config: {},
          config_withheld: false,
          unavailable: null,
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
          has_resource_hooks: hooks,
          unused_by_problem: unused,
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
    'Edit problem',
    'Delete',
  ]);
  await menu.getByRole('menuitem', { name: 'Edit problem' }).click();

  await expect(page).toHaveURL(/\/problems\/1\?tab=edit$/);
  const sections = page.getByRole('navigation', { name: 'Problem sections' });
  await expect(sections.getByRole('link')).toHaveText([
    'Statement and limits',
    'Attachments',
    'Test cases',
    'Grader and header files',
    'Plugin settings',
  ]);
  for (const name of [
    'Statement and limits',
    'Attachments',
    'Test cases',
    'Grader and header files',
    'Plugin settings',
  ]) {
    await expect(page.getByRole('region', { name })).toBeVisible();
  }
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
    'Test cases, needs attention',
    'Grader and header files',
    'Plugin settings',
  ]);
  const current = sections.locator('[aria-current="location"]');
  await expect(current).toHaveText('Statement and limits');

  await sections.getByRole('link', { name: /Test cases/ }).click();
  await expect(page).toHaveURL(/tab=edit#tests$/);
  await expect(current).toHaveText('Test cases, needs attention');
  await expect(header).toBeInViewport();
  await expect(
    page.getByRole('region', { name: 'Test cases' }),
  ).toBeInViewport();

  // Each thing the problem lacks leads to where it is fixed.
  await page.getByRole('link', { name: 'Fix in Test cases' }).click();
  await expect(current).toHaveText('Test cases, needs attention');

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

// A plugin without hooks the switch gates, such as a checker or a language,
// runs wherever a problem uses it, so an unset switch says nothing.
test('a plugin the switch does not gate never reads as off', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockSettings(page, { enabled: false, hooks: false });
  await page.goto('/problems/1?tab=edit');
  const limits = page.getByRole('region', { name: 'compiler › Limits' });
  await expect(limits.getByRole('row').nth(1)).toBeVisible();
  await expect(limits.getByText('Not running for this problem')).toHaveCount(0);
});

// Settings of a plugin for another problem type (an interactive evaluator on
// a batch problem) are never read, so they wait behind a button.
test('settings the problem never reads wait behind a button', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockSettings(page, { enabled: false, hooks: false, unused: true });
  await page.goto('/problems/1?tab=edit');
  const limits = page.getByRole('region', { name: 'compiler › Limits' });
  await expect(
    page.getByRole('region', { name: 'zeta-tools › archive' }),
  ).toBeVisible();
  await expect(limits).toHaveCount(0);

  const toggle = page.getByRole('button', {
    name: 'Show 1 setting for other problem types',
  });
  await toggle.click();
  await expect(limits.getByText('Not used by this problem')).toBeVisible();
  await expect(limits.getByText('Not running for this problem')).toHaveCount(0);
  await page
    .getByRole('button', { name: 'Hide settings for other problem types' })
    .click();
  await expect(limits).toHaveCount(0);
});

// Whether a plugin runs for the problem is one switch of its own, apart from
// its settings: picking it takes effect at once, for all of them, and the
// editor reads it back.
test("a plugin's status is switched on its own, at once", async ({ page }) => {
  await mockApi(page, 'admin');
  await mockSettings(page);
  const switches: unknown[] = [];
  let enabled: boolean | null = null;
  await page.route('**/api/v1/problems/1/enablement/compiler', (route) => {
    if (route.request().method() === 'PUT') {
      const body = route.request().postDataJSON() as {
        enabled: boolean | null;
      };
      switches.push(body);
      enabled = body.enabled;
    }
    return route.fulfill({ json: { plugin_id: 'compiler', enabled } });
  });
  let cascadeReads = 0;
  page.on('request', (request) => {
    if (request.url().endsWith('/problems/1/config/cascade')) cascadeReads++;
  });
  await page.goto('/problems/1?tab=edit');
  await page
    .getByRole('region', { name: 'compiler › Limits' })
    .getByRole('button', { name: 'Edit compiler › Limits' })
    .click();

  const status = page
    .getByRole('dialog')
    .getByRole('combobox', { name: 'Plugin status' });
  await expect(status).toHaveText('Inherit');
  const before = cascadeReads;
  await status.click();
  await page.getByRole('option', { name: 'Disabled' }).click();
  await expect.poll(() => switches).toEqual([{ enabled: false }]);
  await expect(status).toHaveText('Disabled');
  await expect(status).toHaveAccessibleDescription(
    'Off here; its settings are kept',
  );
  await expect.poll(() => cascadeReads).toBeGreaterThan(before);

  await status.click();
  await page.getByRole('option', { name: 'Inherit' }).click();
  await expect
    .poll(() => switches)
    .toEqual([{ enabled: false }, { enabled: null }]);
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

  await page.getByLabel('Time limit').fill('2000');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect
    .poll(() => saves)
    .toEqual([{ title: 'Renamed' }, { time_limit: 2000 }]);
});

const SOURCE_SCHEMA = {
  type: 'object',
  title: 'Checker source',
  properties: {
    files: {
      type: 'array',
      title: 'Checker source files',
      default: [],
      'x-key': 'filename',
      items: {
        type: 'object',
        format: 'text-file',
        required: ['filename', 'content'],
        properties: {
          filename: { type: 'string', title: 'File name' },
          content: { type: 'string', title: 'Content' },
        },
      },
    },
  },
};

// A plugin's file input, such as a checker's source, is a setting like any
// other: the editor lists its files, and its form takes files dropped or
// picked, one of a listed name replacing it, opens each to edit over many
// lines, and writes new ones, all stored with the save.
test("a plugin's file input lists its files and takes new ones", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const stored = [{ filename: 'checker.cpp', content: 'int main() {}' }];
  const entry = {
    plugin_id: 'theta-checks',
    namespace: 'checker_source',
    config: { files: stored },
    config_withheld: false,
    unavailable: null,
    position: 0,
    updated_at: '2026-01-01T00:00:00Z',
    json_schema: SOURCE_SCHEMA,
  };
  await page.route('**/api/v1/problems/1/config', (route) =>
    route.fulfill({ json: [entry] }),
  );
  await page.route('**/api/v1/problems/1/config/cascade', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'theta-checks',
          namespace: 'checker_source',
          unavailable: null,
          has_resource_hooks: false,
          unused_by_problem: false,
          effective: {
            ...VIEW,
            config: { files: stored },
            source: 'problem',
            is_enabled: true,
            fields: { files: 'problem' },
          },
          inherited: {
            ...VIEW,
            config: { files: [] },
            source: 'default',
            is_enabled: true,
            fields: { files: 'default' },
          },
        },
      ],
    }),
  );
  const saves: unknown[] = [];
  await page.route(
    '**/api/v1/problems/1/config/theta-checks/checker_source',
    (route) => {
      if (route.request().method() === 'PUT') {
        saves.push(route.request().postDataJSON());
        return route.fulfill({ json: { ...entry, ...saves.at(-1)! } });
      }
      return route.fulfill({ json: entry });
    },
  );
  await page.goto('/problems/1?tab=edit');

  const source = page.getByRole('region', {
    name: 'theta-checks › Checker source',
  });
  await expect(source.getByRole('row')).toHaveText([
    'SettingValueComes from',
    'Checker source fileschecker.cppProblem',
  ]);
  await source
    .getByRole('button', { name: 'Edit theta-checks › Checker source' })
    .click();

  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('checker.cpp')).toBeVisible();
  await dialog.locator('input[type=file]').setInputFiles([
    {
      name: 'checker.cpp',
      mimeType: 'text/plain',
      buffer: Buffer.from('#include "testlib.h"'),
    },
    {
      name: 'testlib.h',
      mimeType: 'text/plain',
      buffer: Buffer.from('// testlib'),
    },
  ]);
  await expect(dialog.getByText('testlib.h')).toBeVisible();

  // A file opens to be read and edited over many lines, in place.
  await dialog.getByRole('button', { name: 'Open testlib.h' }).click();
  const content = dialog.getByRole('textbox', { name: 'Content of testlib.h' });
  await expect(content).toHaveValue('// testlib');
  await content.fill('// testlib\n#pragma once\n');
  // A file can be written from nothing, and renamed while open.
  await dialog.getByRole('button', { name: 'New file' }).click();
  const name = dialog.getByRole('textbox', { name: 'File name' });
  await expect(name).toHaveValue('untitled.txt');
  // Typing goes on through a name another file holds.
  await name.fill('');
  await name.pressSequentially('testlib.h');
  await expect(dialog.getByText('Name already in use')).toBeVisible();
  await name.pressSequentially('pp');
  await expect(name).toHaveValue('testlib.hpp');
  await expect(dialog.getByText('Name already in use')).toBeHidden();
  await name.fill('notes.txt');
  await name.blur();
  // Left on a taken name, the file keeps the name it had when the field was
  // entered.
  await name.fill('checker.cpp');
  await name.blur();
  await expect(name).toHaveValue('notes.txt');
  // Even when the taken name was typed letter by letter, which saves each
  // free name on the way to it.
  await name.fill('');
  await name.pressSequentially('checker.cpp');
  await expect(dialog.getByText('Name already in use')).toBeVisible();
  await name.blur();
  await expect(name).toHaveValue('notes.txt');
  await expect(
    dialog.getByRole('button', { name: 'Open notes.txt' }),
  ).toBeVisible();
  // A binary is not taken as text.
  await dialog.locator('input[type=file]').setInputFiles({
    name: 'a.out',
    mimeType: 'application/octet-stream',
    buffer: Buffer.from([0x7f, 0x45, 0x4c, 0x46, 0x00, 0x01]),
  });
  await expect(dialog.getByText("Couldn't read a.out as text.")).toBeVisible();
  await dialog
    .getByRole('textbox', { name: 'Content of notes.txt' })
    .fill('line one\nline two');
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  await expect
    .poll(() => saves)
    .toEqual([
      {
        config: {
          files: [
            { filename: 'checker.cpp', content: '#include "testlib.h"' },
            { filename: 'testlib.h', content: '// testlib\n#pragma once\n' },
            { filename: 'notes.txt', content: 'line one\nline two' },
          ],
        },
      },
    ]);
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
        has_resource_hooks: false,
        unused_by_problem: false,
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

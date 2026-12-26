import type { Page } from '@playwright/test';

import { expect, judgement, mockApi, numberedPage, problem, test } from './api';

// What a setter typed or changed is never lost without a word: a request
// that gets no answer says so and keeps the form, a form with unsaved edits
// asks before it goes, and what changes or deletes results asks first.

const CONNECTION = 'Cannot reach the server.';

const SCHEMA = {
  type: 'object',
  title: 'Limits',
  properties: {
    flags: { type: 'string', title: 'Compiler flags' },
    entries: {
      type: 'array',
      title: 'Entries',
      items: {
        type: 'object',
        properties: { name: { type: 'string', title: 'Name', minLength: 1 } },
      },
    },
  },
};

const VIEW = {
  levels: { contest_problem: null, contest: null, problem: null, plugin: null },
  withheld: [],
  config: {},
  source: 'default',
  is_enabled: true,
  fields: {},
};

/** Problem 1's plugin settings: two plugins, each with one namespace. */
async function mockSettings(page: Page) {
  const plugins = ['compiler', 'checkers'];
  await page.route('**/api/v1/problems/1/config', (route) =>
    route.fulfill({
      json: plugins.map((plugin_id) => ({
        plugin_id,
        namespace: 'limits',
        config: {},
        config_withheld: false,
        unavailable: null,
        position: 0,
        updated_at: null,
        json_schema: SCHEMA,
      })),
    }),
  );
  await page.route('**/api/v1/problems/1/config/cascade', (route) =>
    route.fulfill({
      json: plugins.map((plugin_id) => ({
        plugin_id,
        namespace: 'limits',
        unavailable: null,
        has_resource_hooks: true,
        unused_by_problem: false,
        effective: VIEW,
        inherited: VIEW,
      })),
    }),
  );
}

/** Opens the settings of problem 1's first plugin. */
async function openSettings(page: Page) {
  await page.goto('/problems/1?tab=edit#settings');
  await page
    .getByRole('region', { name: 'Plugin settings' })
    .getByRole('button', { name: /^(Edit|Set)/ })
    .first()
    .click();
  const sheet = page.getByRole('dialog', { name: /Sum of Two Integers/ });
  await expect(sheet.getByLabel('Compiler flags')).toBeVisible();
  return sheet;
}

const testCase = (id: number) => ({
  id,
  problem_id: 1,
  label: `t${id}`,
  position: id,
  score: 10,
  is_sample: false,
  description: null,
  input_preview: '1 2',
  output_preview: '3',
  created_at: '2025-10-01T00:00:00Z',
});

const text = (value: string) => ({ state: 'text', text: value });

/** Lists `ids` as problem 1's test cases, read when asked. */
async function listTestCases(page: Page, ids: () => number[]) {
  await page.route('**/api/v1/problems/1/test-cases?**', (route) =>
    route.fulfill({ json: numberedPage(ids().map(testCase)) }),
  );
}

const lost = (page: Page, url: string | RegExp, method: string) =>
  page.route(url, (route) =>
    route.request().method() === method ? route.abort() : route.fallback(),
  );

test('plugin settings whose save gets no answer say so and keep the edits', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockSettings(page);
  await lost(page, '**/api/v1/problems/1/config/compiler/limits', 'PUT');
  const sheet = await openSettings(page);
  await sheet.getByLabel('Compiler flags').fill('-O2');
  await sheet.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(sheet.getByText(CONNECTION)).toBeVisible();
  await expect(
    sheet.getByRole('button', { name: 'Save', exact: true }),
  ).toBeEnabled();
  await expect(sheet.getByLabel('Compiler flags')).toHaveValue('-O2');
});

test('unsaved plugin settings are asked about before another tab, or closing, drops them', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockSettings(page);
  const sheet = await openSettings(page);
  const flags = sheet.getByLabel('Compiler flags');
  const prompt = page.getByRole('dialog', { name: 'Leave without saving?' });
  await flags.fill('-O2');

  await sheet.getByRole('tab', { name: 'checkers' }).click();
  await prompt.getByRole('button', { name: 'Keep editing' }).click();
  await expect(flags).toHaveValue('-O2');

  await page.keyboard.press('Escape');
  await expect(prompt).toBeVisible();
  await prompt.getByRole('button', { name: 'Leave' }).click();
  await expect(sheet).toHaveCount(0);

  // With nothing typed the sheet closes at once.
  await openSettings(page);
  await page.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  await expect(prompt).toHaveCount(0);
});

test('a setting refused before it is sent is named beside the save', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockSettings(page);
  const sheet = await openSettings(page);
  await sheet.getByRole('button', { name: 'Add item' }).click();
  await sheet.getByLabel('Name', { exact: true }).fill('x');
  await sheet.getByLabel('Name', { exact: true }).fill('');
  await sheet.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(sheet.getByText(/Fix these fields first/)).toBeVisible();
  await expect(sheet.getByRole('listitem').getByText(/^Entries/)).toBeVisible();
});

test('a statement or test case whose save gets no answer says so', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await listTestCases(page, () => [1]);
  await lost(page, '**/api/v1/problems/1', 'PATCH');
  await lost(page, '**/api/v1/problems/1/test-cases?force=false', 'POST');
  await page.goto('/problems/1?tab=edit');
  const statement = page.getByRole('region', { name: 'Statement and limits' });
  await statement.getByLabel('Title').fill('Another title');
  await statement.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(CONNECTION)).toHaveCount(1);
  await expect(statement.getByRole('button', { name: 'Save' })).toBeEnabled();

  await page.getByRole('button', { name: 'Create test case' }).click();
  const dialog = page.getByRole('dialog', { name: 'Create test case' });
  await expect(dialog.getByText('Worth 0 points until')).toBeVisible();
  await dialog.getByLabel('Label').fill('t9');
  await dialog.getByRole('button', { name: 'Create test case' }).click();
  await expect(page.getByText(CONNECTION)).toHaveCount(2);
  await expect(dialog.getByLabel('Label')).toHaveValue('t9');

  // Closing it with what was typed asks first.
  await page.keyboard.press('Escape');
  await page
    .getByRole('dialog', { name: 'Leave without saving?' })
    .getByRole('button', { name: 'Leave' })
    .click();
  await expect(dialog).toHaveCount(0);
});

test('an emptied limit stays empty and is not saved', async ({ page }) => {
  await mockApi(page, 'admin');
  const sent: unknown[] = [];
  await page.route('**/api/v1/problems/1', (route) => {
    if (route.request().method() !== 'PATCH') return route.fallback();
    sent.push(route.request().postDataJSON());
    return route.fulfill({ json: { ...problem(1), time_limit: 2500 } });
  });
  await page.goto('/problems/1?tab=edit');
  const statement = page.getByRole('region', { name: 'Statement and limits' });
  const limit = statement.getByLabel('Time limit');
  await limit.fill('');
  await limit.blur();
  await expect(limit).toHaveValue('');
  await statement.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Enter a time limit.')).toBeVisible();
  expect(sent).toEqual([]);

  // Results judged under the old limit stay until a rejudge, so the save
  // leads to the problem's submissions.
  await limit.fill('2500');
  await statement.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => sent).toEqual([{ time_limit: 2500 }]);
  await page.getByRole('button', { name: 'Rejudge submissions' }).click();
  await expect(page).toHaveURL(/\/admin\/submissions\?problem=1$/);
});

test('a test case keeps a label, and a file that is not text is refused', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await listTestCases(page, () => [1]);
  await page.route('**/api/v1/problems/1/test-cases/1', (route) =>
    route.fulfill({
      json: {
        id: 1,
        problem_id: 1,
        label: 't1',
        position: 1,
        score: 10,
        is_sample: false,
        description: null,
        input: text('1 2'),
        input_size: 3,
        input_preview: '1 2',
        expected_output: text('3'),
        output_preview: '3',
        output_size: 1,
        created_at: '2025-10-01T00:00:00Z',
      },
    }),
  );
  await page.goto('/problems/1?tab=edit');
  const tests = page.getByRole('region', { name: 'Test cases' });
  await tests.getByRole('row', { name: /t1/ }).getByLabel('Edit').click();
  const dialog = page.getByRole('dialog', { name: 'Edit test case' });
  const label = dialog.getByLabel('Label');
  for (const blank of ['', '  ']) {
    await label.fill(blank);
    await dialog.getByRole('button', { name: 'Save' }).click();
    expect(
      await label.evaluate((el: HTMLInputElement) => el.checkValidity()),
    ).toBe(false);
  }

  await dialog
    .locator('input[type=file]')
    .first()
    .setInputFiles({
      name: 'gbk.in',
      mimeType: 'text/plain',
      buffer: Buffer.from([0xd6, 0xd0, 0x0a]),
    });
  await expect(page.getByText(/gbk\.in isn't UTF-8 text/)).toBeVisible();
  await expect(dialog.getByLabel('Input', { exact: true })).toHaveValue('1 2');
});

test('a bulk change goes out in requests the server takes, and one refused for deleted tests drops them', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  let ids = Array.from({ length: 1500 }, (_, i) => i + 1);
  await page.route('**/api/v1/problems/1/test-cases?**', (route) => {
    const query = new URL(route.request().url()).searchParams;
    const per = Number(query.get('per_page'));
    const at = Number(query.get('page'));
    return route.fulfill({
      json: {
        data: ids.slice((at - 1) * per, at * per).map(testCase),
        pagination: {
          page: at,
          per_page: per,
          total: ids.length,
          total_pages: Math.ceil(ids.length / per),
        },
      },
    });
  });
  const sizes: number[] = [];
  await page.route('**/api/v1/problems/1/test-cases/bulk?**', (route) => {
    const sent = (route.request().postDataJSON() as { test_case_ids: number[] })
      .test_case_ids;
    sizes.push(sent.length);
    return sent.every((id) => ids.includes(id))
      ? route.fulfill({ json: { updated: sent.length } })
      : route.fulfill({
          status: 404,
          json: { code: 'NOT_FOUND', message: 'Test case IDs not found' },
        });
  });
  await page.goto('/problems/1?tab=edit');
  const tests = page.getByRole('region', { name: 'Test cases' });
  await tests.getByLabel('Select every test case').check();
  const bar = tests.getByRole('region', { name: 'Selection' });
  await bar.getByRole('button', { name: 'Select all 1,500 matches' }).click();
  await expect(bar).toContainText(/1,?500 selected/);
  await bar.getByRole('button', { name: 'Mark as sample' }).click();
  await expect(page.getByText(/Updated 1,?500 test cases/)).toBeVisible();
  expect(sizes).toEqual([1000, 500]);

  // Two of them were deleted elsewhere: the score stays to be tried again.
  ids = ids.slice(2);
  await bar.getByRole('button', { name: 'Set score' }).click();
  const score = page.getByRole('spinbutton', { name: 'Score' });
  await score.fill('10001');
  await expect(page.getByRole('button', { name: 'Apply' })).toBeDisabled();
  await score.fill('5');
  await page.getByRole('button', { name: 'Apply' }).click();
  await expect(
    page.getByText('2 selected test cases no longer exist'),
  ).toBeVisible();
  await expect(bar).toContainText(/1,?498 selected/);
  await expect(score).toHaveValue('5');
});

test('a version being judged is followed to its result, and applying or discarding it asks first', async ({
  page,
}) => {
  await page.clock.install({ time: new Date('2026-06-01T10:00:00Z') });
  await mockApi(page, 'admin');
  const candidate = {
    ...judgement(12, 1),
    version: 2,
    is_current: false,
    verdict: 'Accepted',
  };
  let judged = false;
  await page.route('**/api/v1/submissions/1/judgements', (route) =>
    route.fulfill({
      json: [
        judged
          ? candidate
          : {
              ...candidate,
              status: 'Running',
              verdict: null,
              is_finalized: false,
            },
        { ...judgement(11, 1), verdict: 'WrongAnswer' },
      ],
    }),
  );
  const applied: string[] = [];
  await page.route('**/api/v1/submissions/1/judgements/12/*', (route) => {
    applied.push(new URL(route.request().url()).pathname.split('/').at(-1)!);
    return route.fulfill({ json: { id: 1, status: 'Judged' } });
  });
  await page.goto('/submissions/1');
  await expect(page.getByText('v2', { exact: true })).toBeVisible();
  const row = page.getByRole('button', { name: 'Apply', exact: true });
  await expect(row).toHaveCount(0);
  judged = true;
  await page.clock.runFor(10_000);
  await expect(row).toHaveCount(1);
  await expect(
    page.getByRole('button', { name: 'Expand version 2' }),
  ).toHaveAttribute('aria-expanded', 'false');

  await page.getByRole('button', { name: 'Discard' }).click();
  const discard = page.getByRole('dialog', { name: 'Discard version 2?' });
  await discard.getByRole('button', { name: 'Cancel' }).click();
  expect(applied).toEqual([]);

  await row.click();
  await page
    .getByRole('dialog', { name: 'Apply version 2?' })
    .getByRole('button', { name: 'Apply' })
    .click();
  await expect(page.getByText('Version applied.')).toBeVisible();
  expect(applied).toEqual(['apply']);

  await page.getByRole('button', { name: 'Rejudge now' }).click();
  await expect(
    page.getByRole('dialog', { name: 'Rejudge 1 submission?' }),
  ).toBeVisible();
});

test("a problem in a contest is edited without leaving it, and its rows' results open by keyboard", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.goto('/contests/1/problems');
  const edit = page.getByRole('button', { name: 'Actions' }).first();
  await edit.click();
  await page.getByRole('menuitem', { name: 'Edit problem' }).click();
  await expect(page).toHaveURL(/\/contests\/1\/problems\/\d+\?tab=edit$/);
  await expect(
    page.getByRole('region', { name: 'Statement and limits' }),
  ).toBeVisible();

  await page.goto('/admin/submissions');
  const toggle = page
    .getByRole('button', { name: /^Result of submission/ })
    .first();
  await toggle.focus();
  await page.keyboard.press('Enter');
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
});

test('a problem in no contest can be held, found by its title', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const held: unknown[] = [];
  await page.route('**/api/v1/admin/system/holds', (route) => {
    held.push(route.request().postDataJSON());
    return route.abort();
  });
  await page.goto('/admin/system');
  await page.getByRole('button', { name: 'Hold judging' }).first().click();
  const dialog = page.getByRole('dialog', { name: 'Hold judging' });
  await dialog.getByRole('button', { name: /^One problem/ }).click();
  await dialog.getByLabel('Reason').fill('Fixing test 14');
  await dialog.getByRole('button', { name: 'Problem', exact: true }).click();
  await page
    .getByRole('combobox', { name: 'Search problems by title or ID' })
    .fill('Sum');
  await page.getByRole('option', { name: /Sum of Two Integers/ }).click();
  await dialog.getByRole('button', { name: 'Hold judging' }).click();
  // No answer: the dialog says so and keeps the reason.
  await expect(page.getByText(CONNECTION)).toBeVisible();
  await expect(dialog.getByLabel('Reason')).toHaveValue('Fixing test 14');
  expect(held).toEqual([{ problem_id: 1, reason: 'Fixing test 14' }]);
});

import { expect, type Page, test } from '@playwright/test';

import { mockApi } from './api';

// A format a fixture plugin reads, named and explained in its own pack.
const FORMAT = { plugin_id: 'pkg-fixture', id: 'classic' };
const TRANSLATIONS = {
  en: {
    'pkg-fixture.packageFormat.classic.title': 'Classic',
    'pkg-fixture.packageFormat.classic.hint':
      'Export the full package as a ZIP.',
    'pkg-fixture.note.checker': 'The checker {name} runs as a testlib checker.',
    'pkg-fixture.note.noTimeLimit': 'The package sets no time limit.',
  },
};

const preview = (overrides: Record<string, unknown>) => ({
  package: 'a'.repeat(64),
  format: FORMAT,
  candidates: [FORMAT],
  title: 'Fallback',
  statements: [
    { language: 'en', title: 'Sum of Two', content: 'Add them.' },
    { language: 'ru', title: 'Сумма', content: 'Сложите.' },
  ],
  time_limit_ms: 2000,
  memory_limit_kb: 262144,
  problem_type: 'standard',
  checker_format: 'testlib',
  checker_files: ['check.cpp', 'testlib.h'],
  test_count: 12,
  sample_count: 2,
  test_groups: [
    { name: '0', tests: 2, samples: 2, score: 0 },
    { name: '1', tests: 10, samples: 0, score: 100 },
  ],
  attachments: [],
  additional_files: [],
  configs: [],
  notes: [
    {
      level: 'info',
      source: 'pkg-fixture',
      key: 'pkg-fixture.note.checker',
      params: { name: 'check.cpp' },
      message: 'The checker check.cpp runs as a testlib checker',
    },
  ],
  importable: true,
  ...overrides,
});

const GOOD = preview({});
const BROKEN = preview({
  package: 'b'.repeat(64),
  title: 'Broken',
  statements: [],
  time_limit_ms: null,
  test_count: 0,
  sample_count: 0,
  test_groups: [],
  checker_files: [],
  importable: false,
  notes: [
    {
      level: 'error',
      source: null,
      key: 'packageImport.note.missingFile',
      params: { path: 'tests/01.a' },
      message: "The package holds no 'tests/01.a'",
    },
    {
      level: 'warning',
      source: 'pkg-fixture',
      key: 'pkg-fixture.note.noTimeLimit',
      params: {},
      message: 'No time limit',
    },
  ],
});

async function serveImports(page: Page) {
  await page.route(/\/api\/v1\/problem-packages\/formats$/, (route) =>
    route.fulfill({ json: { formats: [FORMAT] } }),
  );
  await page.route(/\/api\/v1\/problem-packages$/, (route) => {
    const body = route.request().postDataBuffer()?.toString('latin1') ?? '';
    return route.fulfill({
      status: 201,
      json: body.includes('broken.zip') ? BROKEN : GOOD,
    });
  });
  const imports: unknown[] = [];
  await page.route(/\/api\/v1\/problem-packages\/a+\/import$/, (route) => {
    imports.push(route.request().postDataJSON());
    return route.fulfill({
      status: 201,
      json: { id: 42, title: 'Sum of Two' },
    });
  });
  return imports;
}

function zip(name: string) {
  return { name, mimeType: 'application/zip', buffer: Buffer.from('PK') };
}

// A setter imports a round's packages: the list page leads to the import
// page, each package is reviewed on its own card, the one that cannot import
// says why and stays out, and the other is created with the batch's choices.
test('packages are reviewed, then the importable ones are created', async ({
  page,
}) => {
  // Routes added later answer first, so these go after the mock API.
  const unanswered = await mockApi(page, 'admin', {
    translations: TRANSLATIONS,
  });
  const imports = await serveImports(page);

  await page.goto('/problems');
  await page.getByRole('link', { name: 'Import packages' }).click();
  await expect(page).toHaveURL(/\/problems\/import$/);
  await expect(
    page.getByText('Export the full package as a ZIP.'),
  ).toBeVisible();

  await page
    .getByRole('button', { name: 'Add problem packages' })
    .locator('input[type=file]')
    .setInputFiles([zip('sum.zip'), zip('broken.zip')]);

  const good = page.getByRole('article', { name: 'Sum of Two' });
  const broken = page.getByRole('article', { name: 'Broken' });
  await expect(good.getByText('12 tests, 2 samples')).toBeVisible();
  await expect(good.getByText('Ready')).toBeVisible();
  await expect(broken.getByText("Can't import")).toBeVisible();
  await expect(
    broken.getByText('The package has no tests/01.a, which the import needs.'),
  ).toBeVisible();
  await expect(
    broken.getByText('The package sets no time limit.'),
  ).toBeVisible();
  await expect(page.getByRole('status').last()).toHaveText(
    "1 problem ready, 1 can't be imported",
  );

  await good.getByRole('button', { name: 'Show details' }).click();
  await expect(
    good.getByText('The checker check.cpp runs as a testlib checker.'),
  ).toBeVisible();
  await page.screenshot({
    path: test.info().outputPath('review.png'),
    fullPage: true,
  });

  await page.getByRole('button', { name: 'Import 1 problem' }).click();
  await expect(good.getByText('Imported')).toBeVisible();
  await expect(good.getByRole('link', { name: 'Open editor' })).toHaveAttribute(
    'href',
    '/problems/42?tab=edit',
  );
  expect(imports).toEqual([
    {
      format: 'pkg-fixture/classic',
      statement_language: 'en',
      default_contest_type: 'alpha-rules',
    },
  ]);
  expect(
    unanswered.filter((call) => !call.startsWith('GET /problems/42')),
  ).toEqual([]);
});

// Without a plugin that reads packages, the list offers no import.
test('the list offers no import when nothing reads packages', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.goto('/problems');
  await expect(
    page.getByRole('button', { name: 'Create Problem' }),
  ).toBeVisible();
  await expect(page.getByRole('link', { name: 'Import packages' })).toHaveCount(
    0,
  );
});

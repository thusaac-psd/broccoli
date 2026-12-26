import { expect, type Page, test } from '@playwright/test';

import { mockApi, problem } from './api';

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

/** An import job that has already ended with `result`, as a request answers it. */
function ended(kind: string, result: Record<string, unknown>) {
  return {
    id: 1,
    kind,
    status: 'done',
    progress: { done: 1, total: 1 },
    result,
    error: null,
    created_at: '2026-01-01T00:00:00Z',
    finished_at: '2026-01-01T00:00:00Z',
  };
}

async function serveImports(page: Page) {
  await page.route(/\/api\/v1\/problem-packages\/formats$/, (route) =>
    route.fulfill({ json: { formats: [FORMAT] } }),
  );
  await page.route(/\/api\/v1\/problem-packages$/, (route) => {
    const body = route.request().postDataBuffer()?.toString('latin1') ?? '';
    return route.fulfill({
      status: 202,
      json: ended('package_preview', {
        kind: 'package_preview',
        preview: body.includes('broken.zip') ? BROKEN : GOOD,
      }),
    });
  });
  const imports: unknown[] = [];
  await page.route(/\/api\/v1\/problem-packages\/a+\/import$/, (route) => {
    imports.push(route.request().postDataJSON());
    return route.fulfill({
      status: 202,
      json: ended('package_import', {
        kind: 'problem',
        problem: { ...problem(1), id: 42, title: 'Sum of Two' },
      }),
    });
  });
  return imports;
}

function zip(name: string) {
  return { name, mimeType: 'application/zip', buffer: Buffer.from('PK') };
}

/**
 * Opens a package's details: the pane beside the table on a wide screen,
 * a sheet on a phone. Answers the details.
 */
async function openPackage(page: Page, title: string) {
  await page.getByRole('button', { name: `Show ${title}` }).click();
  return page.getByRole('region', { name: title });
}

/** Closes the details sheet on a phone; the pane stays on a wide screen. */
async function closePackage(page: Page) {
  if (await page.getByRole('dialog').isVisible()) {
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toHaveCount(0);
  }
}

// A setter imports a round's packages: the list page leads to the import
// page, the batch is one table, the package that cannot import says why in
// its row and its details, and the other is created with the batch's
// choices.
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

  const rows = page.getByRole('row');
  await expect(rows.filter({ hasText: 'Sum of Two' })).toContainText('Ready');
  const brokenRow = rows.filter({ hasText: 'Broken' });
  await expect(brokenRow).toContainText("Can't import");
  // The row says why without being opened.
  await expect(brokenRow).toContainText(
    'The package has no tests/01.a, which the import needs.',
  );
  await expect(page.getByRole('status').last()).toHaveText(
    "1 ready, 1 can't import",
  );

  const broken = await openPackage(page, 'Broken');
  await expect(
    broken.getByText('The package sets no time limit.'),
  ).toBeVisible();
  await closePackage(page);

  const good = await openPackage(page, 'Sum of Two');
  await expect(good.getByText('12 tests, 2 samples').first()).toBeVisible();
  await expect(
    good.getByText('The checker check.cpp runs as a testlib checker.'),
  ).toBeVisible();
  await good.getByRole('tab', { name: 'Tests (12)' }).click();
  await expect(good.getByRole('cell', { name: '100' })).toBeVisible();
  await good.getByRole('tab', { name: 'Files (2)' }).click();
  await expect(good.getByRole('cell', { name: 'testlib.h' })).toBeVisible();
  await page.screenshot({
    path: test.info().outputPath('review.png'),
    fullPage: true,
  });
  await closePackage(page);

  await page.getByRole('button', { name: 'Import 1 problem' }).click();
  await expect(rows.filter({ hasText: 'Sum of Two' })).toContainText(
    'Imported',
  );
  const imported = await openPackage(page, 'Sum of Two');
  await expect(
    imported.getByRole('link', { name: 'Open editor' }),
  ).toHaveAttribute('href', '/problems/42?tab=edit');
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
    page.getByRole('button', { name: 'Create problem' }),
  ).toBeVisible();
  await expect(page.getByRole('link', { name: 'Import packages' })).toHaveCount(
    0,
  );
});

// A whole round, one package missing hundreds of files and others with
// dozens of groups and files: every list pages, the missing files read as
// one row, and the batch can be searched and filtered.
test('a long round stays readable', async ({ page }) => {
  await mockApi(page, 'admin', { translations: TRANSLATIONS });
  await page.route(/\/api\/v1\/problem-packages\/formats$/, (route) =>
    route.fulfill({ json: { formats: [FORMAT] } }),
  );
  const missing = Array.from({ length: 300 }, (_, i) => ({
    level: 'error',
    source: null,
    key: 'packageImport.note.missingFile',
    params: { path: `tests/${i + 1}.a` },
    message: 'missing',
  }));
  const groups = Array.from({ length: 60 }, (_, i) => ({
    name: `${i + 1}`,
    tests: 5,
    samples: 0,
    score: 1,
  }));
  await page.route(/\/api\/v1\/problem-packages$/, (route) => {
    const body = route.request().postDataBuffer()?.toString('latin1') ?? '';
    const n = /p(\d+)\.zip/.exec(body)?.[1] ?? '0';
    const json =
      n === '1'
        ? preview({
            package: '1'.repeat(64),
            title: 'Gaps',
            statements: [],
            importable: false,
            notes: missing,
          })
        : preview({
            package: n.repeat(64).slice(0, 64),
            title: `Problem ${n}`,
            statements: [],
            test_groups: groups,
            attachments: Array.from({ length: 30 }, (_, i) => `img${i}.png`),
          });
    return route.fulfill({
      status: 202,
      json: ended('package_preview', {
        kind: 'package_preview',
        preview: json,
      }),
    });
  });

  await page.goto('/problems/import');
  await page
    .getByRole('button', { name: 'Add problem packages' })
    .locator('input[type=file]')
    .setInputFiles(Array.from({ length: 8 }, (_, i) => zip(`p${i + 1}.zip`)));
  await expect(page.getByRole('status').last()).toHaveText(
    "7 ready, 1 can't import",
  );

  const gaps = await openPackage(page, 'Gaps');
  await expect(gaps.getByText(/^The package has no tests\/\d+\.a/)).toHaveCount(
    1,
  );
  await gaps.getByRole('button', { name: 'and 299 more' }).click();
  await expect(gaps.getByText('1–10 of 299')).toBeVisible();
  await gaps.getByRole('button', { name: 'Next' }).click();
  await expect(gaps.getByText('tests/12.a', { exact: false })).toBeVisible();
  await closePackage(page);

  const two = await openPackage(page, 'Problem 2');
  await two.getByRole('tab', { name: 'Tests (12)' }).click();
  await expect(two.getByText('1–20 of 60')).toBeVisible();
  await two.getByRole('tab', { name: 'Files (32)' }).click();
  await expect(two.getByText('1–20 of 32')).toBeVisible();
  await page.screenshot({
    path: test.info().outputPath('long-round.png'),
    fullPage: true,
  });
  await expect(two.getByRole('tab', { name: 'Files (32)' })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await closePackage(page);

  await page.getByRole('button', { name: /All \(8\)/ }).click();
  await page.getByRole('menuitem', { name: 'Needs a look (1)' }).click();
  await expect(page.getByRole('button', { name: /^Show / })).toHaveCount(1);
  await page.getByRole('button', { name: /Needs a look/ }).click();
  await page.getByRole('menuitem', { name: 'All (8)' }).click();
  await page.getByRole('searchbox').fill('problem 7');
  await expect(page.getByRole('button', { name: /^Show / })).toHaveCount(1);
  await expect(
    page.getByRole('button', { name: 'Show Problem 7' }),
  ).toBeVisible();
});

// An import whose outcome is unknown may have created the problem: the
// package leaves the import, so no second click can create it again.
test('an import of unknown outcome is not offered again', async ({ page }) => {
  await mockApi(page, 'admin', { translations: TRANSLATIONS });
  await serveImports(page);
  const keys: string[] = [];
  await page.route(/\/api\/v1\/problem-packages\/a+\/import$/, (route) => {
    keys.push(route.request().headers()['idempotency-key']);
    return route.fulfill({
      status: 409,
      json: { code: 'IDEMPOTENCY_OUTCOME_UNKNOWN', message: 'unknown' },
    });
  });

  await page.goto('/problems/import');
  await page
    .getByRole('button', { name: 'Add problem packages' })
    .locator('input[type=file]')
    .setInputFiles([zip('sum.zip')]);
  await page.getByRole('button', { name: 'Import 1 problem' }).click();
  const sum = await openPackage(page, 'Sum of Two');
  await expect(
    sum.getByText('An earlier attempt may have created it.', { exact: false }),
  ).toBeVisible();
  await closePackage(page);
  await expect(
    page.getByRole('button', { name: 'Import', exact: true }),
  ).toBeDisabled();
  expect(keys).toHaveLength(1);
});

// A file the server cannot read says why in its own row, so a setter
// scanning the batch sees it without opening anything.
test('an unreadable file says why in its row', async ({ page }) => {
  await mockApi(page, 'admin', { translations: TRANSLATIONS });
  await serveImports(page);
  await page.route(/\/api\/v1\/problem-packages$/, (route) =>
    route.fulfill({
      status: 400,
      json: {
        code: 'VALIDATION_ERROR',
        message: 'The package is not a ZIP archive',
      },
    }),
  );

  await page.goto('/problems/import');
  await page
    .getByRole('button', { name: 'Add problem packages' })
    .locator('input[type=file]')
    .setInputFiles([zip('notes.zip')]);
  await expect(
    page.getByRole('row').getByText('The package is not a ZIP archive'),
  ).toBeVisible();
});

// A failed import is tried again as it was read, without reading the
// package again.
test('a failed import is retried as it was', async ({ page }) => {
  await mockApi(page, 'admin', { translations: TRANSLATIONS });
  await serveImports(page);
  let stages = 0;
  page.on('request', (r) => {
    if (r.method() === 'POST' && /\/problem-packages$/.test(r.url()))
      stages += 1;
  });
  const bodies: unknown[] = [];
  await page.route(/\/api\/v1\/problem-packages\/a+\/import$/, (route) => {
    bodies.push(route.request().postDataJSON());
    return bodies.length === 1
      ? route.fulfill({
          status: 422,
          json: { code: 'VALIDATION_ERROR', message: 'Refused' },
        })
      : route.fulfill({
          status: 202,
          json: ended('package_import', {
            kind: 'problem',
            problem: { ...problem(1), id: 42, title: 'Sum of Two' },
          }),
        });
  });

  await page.goto('/problems/import');
  await page
    .getByRole('button', { name: 'Add problem packages' })
    .locator('input[type=file]')
    .setInputFiles([zip('sum.zip'), zip('broken.zip')]);
  await expect(page.getByRole('status').last()).toHaveText(
    "1 ready, 1 can't import",
  );
  await page.getByRole('button', { name: 'Import 1 problem' }).click();
  const sum = await openPackage(page, 'Sum of Two');
  await sum.getByRole('button', { name: 'Try again' }).click();
  await expect(sum.getByRole('link', { name: 'Open editor' })).toBeVisible();
  expect(stages).toBe(2);
  expect(bodies).toHaveLength(2);
  expect(bodies[1]).toEqual(bodies[0]);
});

// Importing one package into a contest stays on the page when adding it to
// the contest failed, so the setter reads why.
test('a problem that could not join the contest says so', async ({ page }) => {
  await mockApi(page, 'admin', { translations: TRANSLATIONS });
  await serveImports(page);
  await page.route(/\/api\/v1\/contests\/1\/problems$/, (route) =>
    route.request().method() === 'POST'
      ? route.fulfill({
          status: 409,
          json: { code: 'CONFLICT', message: 'Label taken' },
        })
      : route.fallback(),
  );

  await page.goto('/contests/1/problems/import');
  await page
    .getByRole('button', { name: 'Add problem packages' })
    .locator('input[type=file]')
    .setInputFiles([zip('sum.zip')]);
  // The contest holds A, B and C, so the package takes D.
  await expect(
    page.getByRole('textbox', { name: 'Label for Sum of Two' }),
  ).toHaveValue('D');
  await page.getByRole('button', { name: 'Import 1 problem' }).click();
  await expect(page).toHaveURL(/\/contests\/1\/problems\/import$/);
  const sum = await openPackage(page, 'Sum of Two');
  await expect(sum.getByRole('link', { name: 'Open editor' })).toBeVisible();
  await expect(sum.getByText(/contest/i).first()).toBeVisible();
});

test('a package whose import gets no answer says so and the batch goes on', async ({
  page,
}) => {
  await mockApi(page, 'admin', { translations: TRANSLATIONS });
  await serveImports(page);
  const second = preview({ package: 'c'.repeat(64), title: 'Second' });
  await page.route(/\/api\/v1\/problem-packages$/, (route) => {
    const body = route.request().postDataBuffer()?.toString('latin1') ?? '';
    return body.includes('second.zip')
      ? route.fulfill({
          status: 202,
          json: ended('package_preview', {
            kind: 'package_preview',
            preview: { ...second, statements: [] },
          }),
        })
      : route.fallback();
  });
  await page.route(/\/api\/v1\/problem-packages\/a+\/import$/, (route) =>
    route.abort(),
  );
  await page.route(/\/api\/v1\/problem-packages\/c+\/import$/, (route) =>
    route.fulfill({
      status: 202,
      json: ended('package_import', {
        kind: 'problem',
        problem: { ...problem(1), id: 43, title: 'Second' },
      }),
    }),
  );
  await page.goto('/problems/import');
  await page
    .locator('input[type=file]')
    .setInputFiles([zip('first.zip'), zip('second.zip')]);
  await page.getByRole('button', { name: 'Import 2 problems' }).click();
  await expect(
    page.getByText(/No answer from the server/).first(),
  ).toBeVisible();
  await expect(page.getByText('1 imported, 1 failed.')).toBeVisible();

  // The editor opens beside the batch, whose warnings stay here.
  const details = await openPackage(page, 'Second');
  await expect(
    details.getByRole('link', { name: 'Open editor' }),
  ).toHaveAttribute('target', '_blank');
});

test('leaving while an import runs asks first', async ({ page }) => {
  await mockApi(page, 'admin', { translations: TRANSLATIONS });
  await serveImports(page);
  // The import never answers while the page is left.
  await page.route(/\/api\/v1\/problem-packages\/a+\/import$/, () => {});
  await page.goto('/problems/import');
  await page.locator('input[type=file]').setInputFiles([zip('first.zip')]);
  await page.getByRole('button', { name: 'Import 1 problem' }).click();
  await expect(page.getByRole('button', { name: 'Importing…' })).toBeVisible();
  await page.getByRole('link', { name: 'Back to problems' }).click();
  const prompt = page.getByRole('dialog', { name: 'Leave during the import?' });
  await prompt.getByRole('button', { name: 'Stay' }).click();
  await expect(page).toHaveURL(/\/problems\/import$/);
});

test('a lone package with warnings stays on the page once imported', async ({
  page,
}) => {
  await mockApi(page, 'admin', { translations: TRANSLATIONS });
  await serveImports(page);
  await page.route(/\/api\/v1\/problem-packages$/, (route) =>
    route.fulfill({
      status: 202,
      json: ended('package_preview', {
        kind: 'package_preview',
        preview: preview({ notes: [BROKEN.notes[1]] }),
      }),
    }),
  );
  await page.goto('/problems/import');
  await page.locator('input[type=file]').setInputFiles([zip('first.zip')]);
  await page.getByRole('button', { name: 'Import 1 problem' }).click();
  await expect(page.getByText('1 problem imported')).toBeVisible();
  await expect(page).toHaveURL(/\/problems\/import$/);
});

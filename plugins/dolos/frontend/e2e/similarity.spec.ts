import { expect, mockApi, NOW, test } from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';

const PATH = '/contests/1/similarity';

// The similarity page, checked as every page is.
for (const theme of ['light', 'dark']) {
  test(`admin ${PATH} (${theme})`, async ({ page }, info) => {
    await checkPage(page, info, {
      viewer: 'admin',
      path: PATH,
      theme,
      served: { plugins: ['dolos'] },
    });
  });
}

test('a flagged pair opens side by side with its matches, and reviews in bulk', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await expect(
    page.getByRole('heading', { name: 'Similarity check' }),
  ).toBeVisible();
  await expect(page.getByText('2 to review').first()).toBeVisible();

  await page
    .getByRole('button', { name: 'Compare', exact: true })
    .first()
    .click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('2 matches')).toBeVisible();
  await expect(
    dialog.getByRole('region', { name: 'Alice Wang' }),
  ).toContainText('best = max(best, sum);');
  await expect(dialog.getByRole('region', { name: 'Bob Li' })).toContainText(
    'answer = max(answer, running);',
  );
  // Long unmatched code is folded until asked for.
  const bob = dialog.getByRole('region', { name: 'Bob Li' });
  await expect(bob).not.toContainText('helper29');
  await bob.getByRole('button', { name: /Show 28 lines/ }).click();
  await expect(bob).toContainText('helper29');
  await page.keyboard.press('Escape');

  await page.getByRole('checkbox', { name: 'Select page' }).check();
  const bar = page.getByRole('region', { name: 'Selected pairs' });
  await expect(bar).toContainText('4 selected');
  const reviewed = page.waitForRequest(
    (r) => r.method() === 'POST' && r.url().endsWith('/contests/1/reviews'),
  );
  await bar.getByRole('button', { name: 'Mark not copied' }).click();
  // The table loads again once the review lands, so the list is not stale.
  const refetched = reviewed.then(() =>
    page.waitForRequest(
      (r) =>
        r.method() === 'GET' &&
        new URL(r.url()).pathname.endsWith('/contests/1/pairs'),
    ),
  );
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Mark not copied' })
    .click();
  const body = (await reviewed).postDataJSON() as {
    pair_ids: number[];
    status: string;
  };
  expect(body.status).toBe('dismissed');
  expect(body.pair_ids).toEqual([1, 2, 3, 4]);
  await refetched;
});

test('a pair opens on its longest match, even below the fold', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await page
    .getByRole('row', { name: /Bob Li.*Carol Chen/ })
    .getByRole('button', { name: 'Compare', exact: true })
    .click();
  const dialog = page.getByRole('dialog');
  for (const name of ['Bob Li', 'Carol Chen']) {
    const pane = dialog.getByRole('region', { name });
    await expect(pane.locator('[data-line="50"]')).toBeInViewport();
    await expect(pane.locator('[data-line="1"]')).not.toBeInViewport();
  }
});

test('reset shows only once the filters move off flagged and unreviewed', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await expect(page.getByText('2 to review').first()).toBeVisible();
  const reset = page.getByRole('button', { name: 'Reset', exact: true });
  await expect(reset).toHaveCount(0);
  await page.getByRole('button', { name: /^Unreviewed/ }).click();
  await page.getByRole('menuitem', { name: 'Any status' }).click();
  await reset.click();
  await expect(page.getByRole('button', { name: /^Unreviewed/ })).toBeVisible();
  await expect(reset).toHaveCount(0);
});

test('groups link contestants who share a solution', async ({ page }) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await page.getByRole('tab', { name: 'Groups' }).click();
  await expect(page.getByText('3 contestants')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Carol Chen' })).toBeVisible();

  // A large group shows its first members, and the rest on request.
  await expect(page.getByRole('button', { name: 'Team 105' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Team 106' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Show 14 more' }).click();
  await expect(page.getByRole('button', { name: 'Team 119' })).toBeVisible();

  // Groups come a page at a time.
  await expect(page.getByRole('button', { name: 'Team 226' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Next' }).click();
  await expect(page.getByRole('button', { name: 'Team 226' })).toBeVisible();
});

test('AI matches compare a contestant with the AI solution they match', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await page.getByRole('tab', { name: /AI matches/ }).click();
  const row = page.getByRole('row', { name: /Grace Wu/ });
  await expect(row).toContainText('claude-opus-5-5 · direct #1');
  await row.getByRole('button', { name: 'Compare', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await expect(
    dialog.getByRole('region', { name: 'claude-opus-5-5 · direct #1' }),
  ).toContainText('cur = max(a[i], cur + a[i]);');
  const reviewed = page.waitForRequest(
    (r) =>
      r.method() === 'POST' &&
      r.url().endsWith('/contests/1/reference-reviews'),
  );
  await dialog.getByRole('button', { name: 'Mark AI code' }).click();
  const body = (await reviewed).postDataJSON() as {
    match_ids: number[];
    status: string;
  };
  expect(body).toMatchObject({ match_ids: [1], status: 'confirmed' });
});

test('AI references upload from the generator file', async ({ page }) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await page.getByRole('tab', { name: 'AI references' }).click();
  await page.getByRole('button', { name: /Maximum subarray/ }).click();
  await expect(page.getByText('deepseek-chat · explained #3')).toBeVisible();

  const added = page.waitForRequest(
    (r) => r.method() === 'POST' && r.url().endsWith('/contests/1/references'),
  );
  await page.getByLabel('Upload').setInputFiles({
    name: 'claude.json',
    mimeType: 'application/json',
    buffer: Buffer.from(
      JSON.stringify({
        references: [
          {
            problem_id: 1,
            language: 'cpp',
            label: 'x #1',
            source: 'int main() {}',
          },
          {
            problem_id: 2,
            language: 'cpp',
            label: 'x #2',
            source: 'int main() {}',
          },
        ],
      }),
    ),
  });
  const body = (await added).postDataJSON() as { references: unknown[] };
  expect(body.references).toHaveLength(2);
  await expect(
    page.getByText('2 references added, 1 already there'),
  ).toBeVisible();
});

test('AI references show the commands that generate them', async ({ page }) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await page.getByRole('tab', { name: 'AI references' }).click();
  await page.getByRole('button', { name: 'Generate with AI' }).click();
  const dialog = page.getByRole('dialog');
  await expect(
    dialog.getByText('--problems ~/Downloads/contest-1-problems.json'),
  ).toBeVisible();
  await expect(dialog.getByText('export DEEPSEEK_API_KEY=...')).toBeVisible();
  await dialog.getByRole('button', { name: 'Windows' }).click();
  await expect(dialog.getByText('$env:DEEPSEEK_API_KEY = "..."')).toBeVisible();

  const brief = page.waitForRequest((r) =>
    r.url().endsWith('/reference-brief'),
  );
  await dialog
    .getByRole('button', { name: 'Problems for the generator' })
    .click();
  await brief;
});

test('AI references add from code files', async ({ page }) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await page.getByRole('tab', { name: 'AI references' }).click();
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('combobox').click();
  await page.getByRole('option', { name: /Maximum subarray/ }).click();
  await dialog.getByLabel('Choose code files').setInputFiles([
    {
      name: 'gpt.cpp',
      mimeType: 'text/plain',
      buffer: Buffer.from('int main() {}'),
    },
    {
      name: 'kimi.py',
      mimeType: 'text/plain',
      buffer: Buffer.from('print(1)'),
    },
  ]);
  await expect(dialog.getByText('2 files to add')).toBeVisible();

  const added = page.waitForRequest(
    (r) => r.method() === 'POST' && r.url().endsWith('/contests/1/references'),
  );
  await dialog.getByRole('button', { name: 'Add', exact: true }).click();
  const body = (await added).postDataJSON() as { references: unknown[] };
  expect(body.references).toEqual([
    {
      problem_id: 1,
      language: 'cpp',
      label: 'gpt.cpp',
      source: 'int main() {}',
    },
    {
      problem_id: 1,
      language: 'python3',
      label: 'kimi.py',
      source: 'print(1)',
    },
  ]);
});

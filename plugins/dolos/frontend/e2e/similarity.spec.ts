import { readFile } from 'node:fs/promises';

import {
  expect,
  mockApi,
  NOW,
  openFilters,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import { MATCHES, OVERVIEW, PAIRS } from './routes';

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
  // Long unmatched code is folded until asked for, in the formatted view
  // the dialog opens in once it is ready.
  await expect(
    dialog.getByRole('group', { name: 'Show code' }),
  ).toHaveAttribute('aria-busy', 'false');
  const bob = dialog.getByRole('region', { name: 'Bob Li' });
  await expect(bob).not.toContainText('helper29');
  await bob.getByRole('button', { name: /Show \d+ lines/ }).click();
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
  await openFilters(page);
  await page.getByRole('button', { name: /^Unreviewed/ }).click();
  await page.getByRole('menuitem', { name: 'Any status' }).click();
  await reset.click();
  await expect(page.getByRole('button', { name: /^Unreviewed/ })).toBeVisible();
  await expect(reset).toHaveCount(0);
});

test('a decision keeps the place in the queue, and a confirmed copy can be disqualified', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  const reviews = new Map<number, 'confirmed' | 'dismissed'>();
  const reviewed = (pair: (typeof PAIRS)[number]) => ({
    ...pair,
    versions_changed: false,
    review: reviews.get(pair.id) ?? ('unreviewed' as const),
  });
  page.on('request', (request) => {
    if (!request.url().endsWith('/contests/1/reviews')) return;
    const body = request.postDataJSON() as {
      pair_ids: number[];
      status: 'confirmed' | 'dismissed';
    };
    for (const id of body.pair_ids) reviews.set(id, body.status);
  });
  await mockApi(page, 'admin', {
    plugins: ['dolos'],
    pluginRoutes: [
      [
        'GET',
        /\/contests\/1\/pairs$/,
        () => {
          const data = PAIRS.map(reviewed).filter(
            (p) => p.review === 'unreviewed',
          );
          return {
            data,
            pagination: {
              page: 1,
              per_page: 25,
              total: data.length,
              total_pages: 1,
            },
          };
        },
      ],
      [
        'GET',
        /\/contests\/1\/pairs\/\d+$/,
        (url) => ({
          data: {
            pair: reviewed(
              PAIRS.find((p) => url.pathname.endsWith(`/${p.id}`))!,
            ),
            left_total: 1,
            right_total: 1,
            fragments: [],
            left: { language: 'cpp', source: 'int main() {}' },
            right: { language: 'cpp', source: 'int main() {}' },
          },
        }),
      ],
    ],
  });
  await page.goto(PATH);
  await page
    .getByRole('button', { name: 'Compare', exact: true })
    .first()
    .click();
  const dialog = page.getByRole('dialog').first();
  await expect(dialog.getByRole('heading')).toContainText('Alice Wang');

  // Not copied: on to the next pair, with the last one still a step back.
  await dialog.getByRole('button', { name: 'Mark not copied' }).click();
  await expect(dialog.getByRole('heading')).toContainText('Carol Chen');
  await expect(
    dialog.getByRole('button', { name: 'Previous pair' }),
  ).toBeEnabled();

  // Copied: the pair stays open for what follows from it.
  await dialog.getByRole('button', { name: 'Mark copied' }).click();
  const disqualify = dialog.getByRole('button', { name: 'Disqualify' });
  await expect(disqualify).toHaveCount(2);
  await expect(dialog.getByRole('button', { name: 'Next pair' })).toBeEnabled();
  await disqualify.first().click();
  await expect(page.getByRole('textbox', { name: /Reason/ })).toHaveValue(
    'Problem A: submissions #20 and #21 are 91% similar',
  );
});

test('the problems tab says how much changed since a check', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await page.getByRole('tab', { name: 'Problems' }).click();
  await expect(page.getByText('4 submissions changed since')).toHaveCount(1);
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
  await expect(
    row.getByRole('link', { name: '3 matched versions' }),
  ).toHaveAttribute(
    'href',
    '/contests/1/similarity?tab=history&problem=1&user=8',
  );
  await expect(page.getByRole('row', { name: /Heidi Xu/ })).toContainText(
    'Reviewed on #19',
  );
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

test('AI signals rows are marked AI code, and the tab counts the unreviewed', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  const tab = page.getByRole('tab', { name: 'AI signals' });
  await expect(tab).toContainText('4');
  await tab.click();
  const panel = page.getByRole('tabpanel', { name: 'AI signals' });
  const row = panel.getByRole('row', { name: /Grace Wu · Submission #23/ });
  await expect(row).toContainText('Unreviewed');
  await row
    .getByRole('checkbox', { name: 'Select Grace Wu, problem B' })
    .click();
  await panel.getByRole('button', { name: 'Mark AI code' }).click();
  const reviewed = page.waitForRequest(
    (r) =>
      r.method() === 'POST' && r.url().endsWith('/contests/1/habits/reviews'),
  );
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Mark AI code' })
    .click();
  const body = (await reviewed).postDataJSON() as {
    rows: [number, number][];
    status: string;
  };
  expect(body).toMatchObject({ rows: [[2, 8]], status: 'confirmed' });
});

test('AI signals name the AI reference a submission is built like and open the two', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await page.getByRole('tab', { name: 'AI signals' }).click();
  const panel = page.getByRole('tabpanel', { name: 'AI signals' });
  await expect(panel).toContainText(
    /Structure is read on 1 of \d+ problems: a problem needs 5 AI references and 30 accepted C\+\+ submissions\./,
  );
  const row = panel.getByRole('row', { name: /Grace Wu · Submission #23/ });
  await row
    .getByRole('button', {
      name: 'Built like claude-opus-5-5 #2 62% of structure shared',
    })
    .click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('claude-opus-5-5 #2');
  await expect(dialog).toContainText('62% of structure shared');
  await expect(dialog).toContainText('Structure score 7.4');
  await expect(
    dialog
      .getByRole('region', { name: 'Grace Wu' })
      .getByRole('link', { name: 'Submission' }),
  ).toHaveAttribute('href', /\/submissions\/21$/);
});

test('AI signals list the habits behind each flag and open the AI match', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  await page.getByRole('tab', { name: 'AI signals' }).click();
  const panel = page.getByRole('tabpanel', { name: 'AI signals' });
  await expect(panel).toContainText(
    'Fitted from 178 AI references and 9126 submissions · flags 1 in 200',
  );
  const row = panel.getByRole('row', { name: /Grace Wu · Submission #17/ });
  await expect(row).toContainText('3 flagged versions');
  await expect(row.getByRole('listitem')).toHaveText([
    'guarded read',
    '.reserve()',
    'cin.tie(nullptr)',
    'no global arrays',
    'no commented-out code',
    'no cin.tie(0)',
  ]);
  await expect(
    row.getByRole('link', { name: '2 problems flagged' }),
  ).toHaveAttribute('href', '/contests/1/similarity?tab=habits&user=8');
  const quoted = panel.getByRole('row', { name: /heidi · Submission #31/ });
  await expect(quoted).toContainText('Assistant comment');
  await expect(quoted).toContainText('Statement marker zephyrTally');
  await expect(quoted).toContainText(
    'Fixed: the prefix sums now start at index one, as requested',
  );
  await expect(
    quoted.getByRole('link', { name: 'Submission #29' }),
  ).toHaveAttribute('href', /\/submissions\/29$/);
  await row.getByRole('button', { name: 'Compare' }).click();
  await expect(
    page
      .getByRole('dialog')
      .getByRole('region', { name: 'claude-opus-5-5 · direct #1' }),
  ).toBeVisible();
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
  await dialog.getByRole('combobox', { name: 'Problem' }).click();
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

for (const tab of ['history', 'matches', 'habits', 'common', 'references']) {
  test('review ' + tab + ' on the similarity page', async ({ page }, info) => {
    await checkPage(page, info, {
      viewer: 'admin',
      path: PATH + '?tab=' + tab,
      theme: 'light',
      served: { plugins: ['dolos'] },
    });
  });
}

test('compare submissions and reference fragments without pair review controls', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH + '?tab=history&user=2');
  await expect(page.getByText('+00:01:43')).toBeVisible();
  await expect(
    page.getByRole('link', { name: 'AI habits · AI structure' }),
  ).toHaveAttribute(
    'href',
    '/contests/1/similarity?tab=habits&problem=1&user=2',
  );
  await page.getByRole('button', { name: 'Set baseline' }).first().click();
  await expect(
    page.getByRole('link', { name: 'Compare with 1' }),
  ).toHaveAttribute('href', '/contests/1/submissions/compare?a=10&b=11');
  await page.getByRole('tab', { name: 'Pairs', exact: true }).click();
  await expect(
    page.getByText('Reviewed on #12 / #17 · Review again'),
  ).toBeVisible();
  await page.getByRole('tab', { name: 'History', exact: true }).click();
  await page.getByRole('button', { name: 'Clear baseline' }).click();
  await expect(
    page.getByRole('link', { name: 'Compare with previous' }),
  ).toHaveAttribute('href', '/contests/1/submissions/compare?a=10&b=11');
  await page.getByRole('button', { name: 'AI match 89%' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Reference covered 55%');
  await expect(
    dialog.getByRole('button', { name: 'Mark AI code' }),
  ).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.getByRole('tab', { name: /AI matches/ }).click();
  await page
    .getByRole('row', { name: /Grace Wu/ })
    .getByRole('button', { name: 'Compare', exact: true })
    .click();
  await expect(dialog).toContainText('Reference covered 55%');
  await expect(
    dialog.getByRole('region', { name: /claude-opus/ }),
  ).toContainText('cur = max(a[i], cur + a[i]);');
  await expect(dialog.getByRole('button', { name: 'Mark copied' })).toHaveCount(
    0,
  );
  await page.keyboard.press('Escape');
  await page.getByRole('tab', { name: 'Shared code' }).click();
  await page.getByRole('button', { name: 'View code' }).click();
  await expect(dialog).toContainText('int main()');
  await expect(dialog).not.toContainText('helper29');
  await dialog.getByRole('link', { name: 'Bob Li' }).click();
  await expect(page.getByRole('tab', { name: 'History' })).toHaveAttribute(
    'aria-selected',
    'true',
  );
});

test('ZIP size comes from the plugin and a selected source maps to a known language', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH + '?tab=references');
  await page.getByRole('button', { name: 'Import ZIP' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.locator('input[type=file]').setInputFiles({
    name: 'large.zip',
    mimeType: 'application/zip',
    buffer: Buffer.alloc(1400 * 1024 + 1),
  });
  await expect(dialog.getByRole('alert')).toContainText('KiB');
  await expect(
    dialog.getByRole('button', { name: 'Import', exact: true }),
  ).toBeDisabled();
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  await dialog.getByLabel('Choose code files').setInputFiles({
    name: 'solution.py',
    mimeType: 'text/plain',
    buffer: Buffer.from('print(42)'),
  });
  await expect(dialog.getByRole('combobox', { name: 'Language' })).toHaveText(
    'Python',
  );
});

test('edit a stored reference with Chinese labels', async ({ page }) => {
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH + '?tab=references');
  await page.getByRole('button', { name: /Maximum subarray/ }).click();
  await page.getByRole('button', { name: '查看', exact: true }).first().click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: '编辑参考解' }).click();
  await dialog.getByLabel('模型或来源').fill('sample');
  const edited = page.waitForRequest(
    (r) => r.method() === 'POST' && r.url().endsWith('/edit'),
  );
  await dialog.getByRole('button', { name: '保存' }).click();
  expect((await edited).postDataJSON()).toMatchObject({
    label: 'sample',
    problem_id: 1,
  });
});
test('integrity review links the top reference match to this contestant', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto('/contests/1/integrity/2');
  await expect(
    page.getByRole('link', { name: 'History', exact: true }),
  ).toHaveAttribute('href', /similarity\?tab=history&user=2$/);
  await expect(
    page.getByRole('link', { name: 'AI signals', exact: true }),
  ).toHaveAttribute('href', /similarity\?tab=habits&user=2$/);
  const link = page.getByRole('link', { name: /Top AI reference match/ });
  await expect(link).toContainText('93%');
  await link.click();
  await expect(page.getByRole('tab', { name: /AI matches/ })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await openFilters(page);
  await expect(
    page.getByRole('button', { name: 'Reset', exact: true }),
  ).toBeVisible();
});

async function exportCsv(page: Page, scope: string) {
  const request = page.waitForRequest(
    (r) =>
      r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/exports'),
  );
  const download = page.waitForEvent('download');
  await page.getByRole('menuitem', { name: scope }).click();
  const response = await download;
  const csv = await readFile(await response.path(), 'utf8');
  expect(csv.startsWith('\uFEFFproblem_label,problem_title,')).toBe(true);
  return {
    filename: response.suggestedFilename(),
    rows: csv.trimEnd().split('\r\n').slice(1),
    body: (await request).postDataJSON() as { kind: string; ids?: number[] },
    query: new URL((await request).url()).searchParams,
  };
}

test('pair exports include search and sort, or just the selection across pages', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', {
    plugins: ['dolos'],
    pluginRoutes: [
      [
        'GET',
        /\/contests\/1\/pairs$/,
        (url) => {
          const page = Number(url.searchParams.get('page'));
          return {
            data: [PAIRS[page - 1]],
            pagination: { page, per_page: 1, total: 2, total_pages: 2 },
          };
        },
      ],
      [
        'POST',
        /\/contests\/1\/exports$/,
        () => ({ data: { id: 'batch', pages: 2, threshold: 75 } }),
      ],
      [
        'GET',
        /\/exports\/batch\/[12]$/,
        (url) => ({
          data: [
            {
              ...PAIRS[url.pathname.endsWith('1') ? 0 : 1],
              left_language: 'cpp',
              right_language: 'cpp',
              run_id: 123,
              reviewed_at_utc: null,
              reviewer: null,
            },
          ],
        }),
      ],
    ],
  });
  await page.goto(PATH);
  const button = page.getByRole('button', { name: 'Export CSV' });
  await page
    .getByRole('textbox', { name: 'Contestant or problem' })
    .fill(' bob ');
  await page.getByRole('columnheader', { name: 'Longest' }).click();
  await button.click();
  await expect(
    page.getByRole('menuitem', { name: /Selected rows/ }),
  ).toBeDisabled();
  const filtered = await exportCsv(page, 'Filtered results');
  expect(filtered.filename).toBe('dolos-1-code-similarity.csv');
  expect(filtered.rows).toHaveLength(2);
  expect(filtered.rows[0]).toContain('alice,bob,97.00,true,unreviewed,true');
  expect(filtered.rows[1]).toContain('bob,carol,91.00');
  expect(filtered.body).toEqual({ kind: 'pairs' });
  expect(Object.fromEntries(filtered.query)).toEqual({
    review: 'unreviewed',
    flagged: 'true',
    search: 'bob',
    sort_by: 'longest',
    sort_order: 'asc',
  });

  await page.getByRole('checkbox', { name: 'Select page' }).check();
  await page.getByRole('button', { name: 'Next page' }).click();
  await expect(
    page.getByRole('row', { name: /Bob Li.*Carol Chen/ }),
  ).toBeVisible();
  await page.getByRole('checkbox', { name: 'Select page' }).check();
  await button.click();
  const selected = await exportCsv(page, 'Selected rows (2)');
  expect(selected.body).toEqual({ kind: 'pairs', ids: [1, 2] });
  expect(selected.query.size).toBe(0);
});

test('all AI matches ignore filters and use the reference threshold', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', {
    plugins: ['dolos'],
    pluginRoutes: [
      [
        'POST',
        /\/contests\/1\/exports$/,
        () => ({ data: { id: 'ai', pages: 1, threshold: 95 } }),
      ],
      [
        'GET',
        /\/exports\/ai\/1$/,
        () => ({
          data: [
            {
              ...MATCHES[0],
              language: 'cpp',
              reference_revision: 2,
              run_id: 124,
              reviewer: null,
              reviewed_at_utc: null,
            },
          ],
        }),
      ],
    ],
  });
  await page.goto(PATH);
  await page.getByRole('tab', { name: /AI matches/ }).click();
  await page
    .getByRole('textbox', { name: 'Contestant, problem or reference' })
    .fill('other');
  await page.getByRole('button', { name: 'Export CSV' }).click();
  const all = await exportCsv(page, 'All results');
  expect(all.filename).toBe('dolos-1-ai-matches.csv');
  expect(all.query.size).toBe(0);
  expect(all.body).toEqual({ kind: 'matches' });
  expect(all.rows[0]).toContain(
    'grace,Grace Wu,10,claude-opus-5-5 · direct #1,93.00,false,unreviewed,false,93.00,55.00',
  );
  expect(all.rows[0]).toContain('/contests/1/submissions/10');
});

test('AI comparisons report progress and failures separately from pair checks', async ({
  page,
}) => {
  await mockApi(page, 'admin', {
    plugins: ['dolos'],
    pluginRoutes: [
      [
        'GET',
        /\/contests\/1\/overview$/,
        () => ({
          data: {
            ...OVERVIEW,
            problems: [
              { ...OVERVIEW.problems[0], reference_status: 'running' },
              {
                ...OVERVIEW.problems[1],
                reference_status: 'failed',
                reference_error: 'Comparison interrupted',
              },
            ],
          },
        }),
      ],
    ],
  });
  await page.goto(PATH + '?tab=matches');
  await expect(
    page.getByRole('status').filter({ hasText: /Comparing AI references/ }),
  ).toContainText('A');
  await expect(
    page.getByRole('alert').filter({ hasText: 'Comparison interrupted' }),
  ).toContainText('B');
  await expect(
    page.getByRole('button', { name: 'Re-check all' }),
  ).toBeEnabled();
  await expect(page.getByRole('row', { name: /Grace Wu/ })).toBeVisible();
  await page.getByRole('tab', { name: 'Problems' }).click();
  await expect(
    page
      .getByRole('tabpanel', { name: 'Problems' })
      .getByRole('alert')
      .filter({ hasText: 'Comparison interrupted' }),
  ).toBeVisible();
});

test('code squeezed onto one line and hidden behind macros reads formatted', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto(PATH);
  const row = page.getByRole('row').filter({ hasText: 'Dave Zhao' });
  await row.getByRole('button', { name: 'Compare', exact: true }).click();
  const dialog = page.getByRole('dialog');
  const dave = dialog.getByRole('region', { name: 'Dave Zhao' });
  const erin = dialog.getByRole('region', { name: 'Erin Liu' });

  // Formatted by default: one statement a line, and each match on its own
  // lines rather than all on line 1.
  const views = dialog.getByRole('group', { name: 'Show code' });
  await expect(
    views.getByRole('button', { name: 'Formatted' }),
  ).toHaveAttribute('aria-pressed', 'true');
  await expect(
    erin.locator('tr', { hasText: 'while (!pq.empty()) {' }),
  ).toBeVisible();
  const ranges = dialog.getByRole('button', { pressed: true }).filter({
    hasText: '↔',
  });
  await expect(ranges).not.toContainText('1 ↔ 1');

  // Expanding the macros shows the loops they hid.
  await views.getByRole('button', { name: 'Macros expanded' }).click();
  await expect(
    dave.locator('tr', { hasText: 'for (int i = (0); i < (m); ++i) {' }),
  ).toBeVisible();
  await expect(dave).toContainText('g[u].push_back({v, w});');
  await expect(dave).not.toContainText('#define');

  // As submitted, Erin's program is one line again, and the choice sticks.
  await views.getByRole('button', { name: 'As submitted' }).click();
  await expect(erin.locator('tr')).toHaveCount(2);
  expect(
    await page.evaluate(() => localStorage.getItem('broccoli.sourceView')),
  ).toBe('original');
});

// The staff's overview of a contest counts the findings nobody has reviewed
// and leads to each list.
test('a contest overview leads to the findings to review', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['dolos'] });
  await page.goto('/contests/1');
  const main = page.getByRole('main');
  await expect(
    main.getByRole('link', { name: '2 similar pairs to review' }),
  ).toHaveAttribute('href', PATH);
  await expect(
    main.getByRole('link', { name: '2 AI matches to review' }),
  ).toHaveAttribute('href', `${PATH}?tab=matches`);
});

import { expect, test } from '@playwright/test';

import { mockApi, openFilters } from './api';

const ISSUE = {
  plugin_id: 'beta-rules',
  scope: 'contest_problem',
  ref_id: '1:1',
  contest_id: 1,
  problem_id: 1,
  label: 'B',
  contest_title: 'Spring Training Contest 2026',
  namespace: 'task',
  json_schema: {
    type: 'object',
    title: 'Subtasks',
    properties: {
      subtasks: {
        type: 'array',
        title: 'Subtask list',
        items: {
          type: 'object',
          properties: {
            test_cases: {
              type: 'array',
              title: 'Test cases',
              items: { type: 'string' },
            },
          },
        },
      },
    },
  },
  errors: [
    {
      path: 'subtasks[1].test_cases[0]',
      message: "this problem has no test case 't2'",
      kind: 'plugin',
      key: null,
      params: {},
    },
  ],
};

const TEST_CASE = {
  id: 7,
  label: 't2',
  position: 0,
  score: 50,
  is_sample: false,
  description: null,
  input_preview: '1 2',
  output_preview: '3',
  input_size: 3,
  output_size: 1,
  input_is_binary: false,
  expected_output_is_binary: false,
  created_at: '2025-10-01T00:00:00Z',
};

/** `data` as the single page of a test case listing. */
function page1<T>(data: T[]) {
  return {
    data,
    pagination: { page: 1, per_page: 20, total: data.length, total_pages: 1 },
  };
}

// Deleting a test case a stored config names is refused with the configs it
// would break; the admin sees them and can delete it anyway.
test('deleting a test case a config names lists the configs it breaks and deletes it once confirmed', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const deletes: string[] = [];
  await page.route('**/api/v1/problems/1/test-cases?**', (route) =>
    route.fulfill({ json: page1([TEST_CASE]) }),
  );
  await page.route('**/api/v1/problems/1/config/issues', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.route('**/api/v1/problems/1/test-cases/7?**', (route) => {
    const url = new URL(route.request().url());
    deletes.push(url.search);
    if (url.searchParams.get('force') === 'true') {
      return route.fulfill({ status: 204 });
    }
    return route.fulfill({
      status: 409,
      json: {
        code: 'CONFIG_WOULD_BREAK',
        message: 'The change would leave 1 stored config(s) refused',
        details: { issues: [ISSUE] },
      },
    });
  });
  await page.goto('/problems/1');
  await page.getByRole('button', { name: 'Edit' }).click();

  await page.getByRole('button', { name: 'Delete' }).last().click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Delete' })
    .click();

  const prompt = page.getByRole('dialog', { name: 'Save this change anyway?' });
  await expect(prompt).toBeVisible();
  // The config reads as its plugin and its tab, each field by its title.
  await expect(
    prompt.getByText('beta-rules › Subtasks in Spring Training Contest 2026'),
  ).toBeVisible();
  await expect(
    prompt.getByText('Subtask list › Item 2 › Test cases › Item 1'),
  ).toBeVisible();
  await prompt.getByRole('button', { name: 'Save anyway' }).click();

  await expect(prompt).toHaveCount(0);
  await expect(page.getByText('Test case deleted')).toBeVisible();
  expect(deletes).toEqual(['?force=false', '?force=true']);
});

// The test cases picked are deleted together once the setter confirms how
// many.
test('picked test cases are deleted together once confirmed', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/problems/1/test-cases?**', (route) =>
    route.fulfill({
      json: page1([
        TEST_CASE,
        { ...TEST_CASE, id: 8, label: 't3', position: 1 },
      ]),
    }),
  );
  await page.route('**/api/v1/problems/1/config/issues', (route) =>
    route.fulfill({ json: [] }),
  );
  const deleted: { search: string; body: unknown }[] = [];
  await page.route('**/api/v1/problems/1/test-cases/bulk?**', (route) => {
    deleted.push({
      search: new URL(route.request().url()).search,
      body: route.request().postDataJSON(),
    });
    return route.fulfill({ json: { deleted: 2 } });
  });
  await page.goto('/problems/1');
  await page.getByRole('button', { name: 'Edit' }).click();

  await page.getByLabel('Select every test case').check();
  const bar = page.getByRole('region', { name: 'Selection' });
  await expect(bar).toContainText('2 selected');
  await bar.getByRole('button', { name: 'Delete' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Delete 2 test cases?');
  await dialog.getByRole('button', { name: 'Delete 2 test cases' }).click();
  await expect(page.getByText('Deleted 2 test cases.')).toBeVisible();
  expect(deleted).toEqual([
    { search: '?force=false', body: { test_case_ids: [7, 8] } },
  ]);
});

// The test cases list narrows to samples or hidden tests, and a selection
// spanning every match is marked as samples or given one score together.
test('test cases filter to samples and take bulk edits across pages', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const listed: URLSearchParams[] = [];
  const all = [TEST_CASE, { ...TEST_CASE, id: 8, label: 't3', position: 1 }];
  await page.route('**/api/v1/problems/1/test-cases?**', (route) => {
    const query = new URL(route.request().url()).searchParams;
    listed.push(query);
    const rows =
      query.get('is_sample') === 'true'
        ? []
        : query.get('per_page') === '100'
          ? all
          : all.slice(0, 1);
    return route.fulfill({
      json: {
        data: rows,
        pagination: {
          page: 1,
          per_page: Number(query.get('per_page')),
          total: query.get('is_sample') === 'true' ? 0 : 2,
          total_pages: 1,
        },
      },
    });
  });
  await page.route('**/api/v1/problems/1/config/issues', (route) =>
    route.fulfill({ json: [] }),
  );
  const edits: unknown[] = [];
  await page.route('**/api/v1/problems/1/test-cases/bulk?**', (route) => {
    edits.push(route.request().postDataJSON());
    return route.fulfill({ json: { updated: 2 } });
  });
  await page.goto('/problems/1?tab=edit');
  const tests = page.getByRole('region', { name: 'Test cases' });

  await openFilters(page);
  await tests.getByRole('button', { name: 'All tests' }).click();
  await page.getByRole('menuitem', { name: 'Samples' }).click();
  await expect(tests).toContainText('No test case matches these filters.');
  expect(listed.at(-1)?.get('is_sample')).toBe('true');
  await tests.getByRole('button', { name: 'Clear filters' }).click();

  await tests.getByLabel('Select every test case').check();
  const bar = tests.getByRole('region', { name: 'Selection' });
  await bar.getByRole('button', { name: 'Select all 2 matches' }).click();
  await expect(bar).toContainText('2 selected');
  await bar.getByRole('button', { name: 'Mark as sample' }).click();
  await expect(page.getByText('Updated 2 test cases.')).toBeVisible();
  await bar.getByRole('button', { name: 'Set score' }).click();
  await page.getByRole('spinbutton', { name: 'Score' }).fill('25');
  await page.getByRole('button', { name: 'Apply' }).click();
  await expect.poll(() => edits.length).toBe(2);
  expect(edits).toEqual([
    { test_case_ids: [7, 8], is_sample: true },
    { test_case_ids: [7, 8], score: 25 },
  ]);
});

// A contest's problems dialog lists what keeps the contest from running: what
// the plugins find wrong with the contest's configs and its problems' configs
// in it, and what each problem still lacks, naming each problem by its label
// in the contest.
test("the contest's problems dialog shows what the contest still lacks", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.route('**/api/v1/contests/1/problems', (route) =>
    route.fulfill({
      json: [
        {
          contest_id: 1,
          problem_id: 1,
          label: 'B',
          position: 0,
          problem_title: 'A + B',
        },
      ],
    }),
  );
  await page.route('**/api/v1/contests/1/readiness', (route) =>
    route.fulfill({
      json: {
        contest_id: 1,
        ready: false,
        issues: [],
        config_issues: [
          {
            plugin_id: 'delta-rules',
            scope: 'contest',
            ref_id: '1',
            contest_id: 1,
            problem_id: null,
            label: null,
            contest_title: 'Spring Training Contest 2026',
            namespace: 'contest',
            json_schema: null,
            errors: [
              {
                path: 'advancement_slots',
                message:
                  'up to 4 contestants can qualify directly, more than the 2 advancement places',
                kind: 'plugin',
                key: null,
                params: {},
              },
            ],
          },
          { ...ISSUE, errors: [{ ...ISSUE.errors[0], path: 'subtasks' }] },
        ],
        problems: [
          {
            problem_id: 1,
            title: 'A + B',
            label: 'B',
            ready: false,
            issues: [{ code: 'no_test_cases' }],
            config_issues: [],
          },
        ],
      },
    }),
  );
  await page.goto('/contests');
  await page
    .getByRole('row', { name: /Spring Training Contest 2026/ })
    .getByRole('button', { name: 'Actions' })
    .click();
  await page.getByRole('menuitem', { name: 'Contest problems' }).click();

  const alert = page.getByRole('dialog').getByRole('alert');
  // A namespace this server knows no schema for reads by its id, each field
  // by its path.
  await expect(alert).toContainText('delta-rules › contest on this contest');
  await expect(alert).toContainText('advancement_slots');
  await expect(alert).toContainText('beta-rules › Subtasks for problem B');
  await expect(alert).toContainText('Subtask list:');
  await expect(alert).toContainText('Problem B: A + B');
  await expect(alert).toContainText('No test cases');
});

// A contest with many problems still lacking things, and a config with many
// errors, show their first few with a way to see the rest.
test("the contest's readiness stays short however much it lacks", async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const problems = Array.from({ length: 12 }, (_, i) => ({
    problem_id: i + 1,
    title: `Problem ${i + 1}`,
    label: String.fromCharCode(65 + i),
    ready: false,
    issues: [{ code: 'no_test_cases' }],
    config_issues: [],
  }));
  await page.route('**/api/v1/contests/1/problems', (route) =>
    route.fulfill({
      json: problems.map((p, position) => ({
        contest_id: 1,
        problem_id: p.problem_id,
        label: p.label,
        position,
        problem_title: p.title,
      })),
    }),
  );
  await page.route('**/api/v1/contests/1/readiness', (route) =>
    route.fulfill({
      json: {
        contest_id: 1,
        ready: false,
        issues: [],
        config_issues: [
          {
            ...ISSUE,
            errors: Array.from({ length: 9 }, (_, i) => ({
              ...ISSUE.errors[0],
              path: `subtasks[${i}].test_cases[0]`,
            })),
          },
        ],
        problems,
      },
    }),
  );
  await page.goto('/contests');
  await page
    .getByRole('row', { name: /Spring Training Contest 2026/ })
    .getByRole('button', { name: 'Actions' })
    .click();
  await page.getByRole('menuitem', { name: 'Contest problems' }).click();

  const alert = page.getByRole('dialog').getByRole('alert');
  await expect(alert).toContainText('Problem E: Problem 5');
  await expect(alert).not.toContainText('Problem F: Problem 6');
  await alert.getByRole('button', { name: 'Show 7 more' }).click();
  await expect(alert).toContainText('Problem L: Problem 12');

  await expect(alert).toContainText('Item 3');
  await expect(alert).not.toContainText('Item 4 ›');
  await alert.getByRole('button', { name: 'Show 6 more' }).click();
  await expect(alert).toContainText('Subtask list › Item 9');
});

// A problem's test cases come a page at a time from the server, which also
// does the search.
test('a problem with many test cases pages and searches them on the server', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const all = Array.from({ length: 45 }, (_, i) => ({
    ...TEST_CASE,
    id: 100 + i,
    label: `case-${i + 1}`,
    position: i,
  }));
  const asked: string[] = [];
  await page.route('**/api/v1/problems/1/test-cases?**', (route) => {
    const url = new URL(route.request().url());
    asked.push(url.search);
    const pageNo = Number(url.searchParams.get('page'));
    const perPage = Number(url.searchParams.get('per_page'));
    const search = url.searchParams.get('search')?.toLowerCase() ?? '';
    const found = all.filter((tc) => tc.label.includes(search));
    return route.fulfill({
      json: {
        data: found.slice((pageNo - 1) * perPage, pageNo * perPage),
        pagination: {
          page: pageNo,
          per_page: perPage,
          total: found.length,
          total_pages: Math.max(1, Math.ceil(found.length / perPage)),
        },
      },
    });
  });
  await page.route('**/api/v1/problems/1/config/issues', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/problems/1');
  await page.getByRole('button', { name: 'Edit' }).click();

  await expect(
    page.getByRole('cell', { name: 'case-20', exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole('cell', { name: 'case-21', exact: true }),
  ).toHaveCount(0);
  const pager = page.getByRole('navigation', { name: 'Pagination' });
  await expect(pager).toContainText('1–20 of 45');
  await pager.getByRole('button', { name: 'Next' }).click();
  await expect(
    page.getByRole('cell', { name: 'case-21', exact: true }),
  ).toBeVisible();
  expect(asked).toContain('?page=2&per_page=20');

  await page
    .getByRole('searchbox', { name: 'Search by label or description' })
    .fill('case-4');
  await expect(
    page.getByRole('cell', { name: 'case-45', exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole('cell', { name: 'case-21', exact: true }),
  ).toHaveCount(0);
  expect(asked.at(-1)).toBe('?page=1&per_page=20&search=case-4');

  await page
    .getByRole('searchbox', { name: 'Search by label or description' })
    .fill('zzz');
  await expect(page.getByText('No test case matches “zzz”.')).toBeVisible();
});

// Deleting the only test case on the last page moves to the page before,
// which still lists the rest.
test('deleting the last test case on the last page goes back a page', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  let all = Array.from({ length: 41 }, (_, i) => ({
    ...TEST_CASE,
    id: 100 + i,
    label: `case-${i + 1}`,
    position: i,
  }));
  await page.route('**/api/v1/problems/1/test-cases?**', (route) => {
    const url = new URL(route.request().url());
    const pageNo = Number(url.searchParams.get('page'));
    const perPage = Number(url.searchParams.get('per_page'));
    return route.fulfill({
      json: {
        data: all.slice((pageNo - 1) * perPage, pageNo * perPage),
        pagination: {
          page: pageNo,
          per_page: perPage,
          total: all.length,
          total_pages: Math.ceil(all.length / perPage),
        },
      },
    });
  });
  await page.route('**/api/v1/problems/1/test-cases/140?**', (route) => {
    all = all.filter((tc) => tc.id !== 140);
    return route.fulfill({ status: 204 });
  });
  await page.route('**/api/v1/problems/1/config/issues', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/problems/1');
  await page.getByRole('button', { name: 'Edit' }).click();

  const pager = page.getByRole('navigation', { name: 'Pagination' });
  await pager.getByRole('button', { name: 'Next' }).click();
  await pager.getByRole('button', { name: 'Next' }).click();
  await expect(pager).toContainText('41–41 of 41');
  await page.getByRole('button', { name: 'Delete' }).last().click();
  await page
    .getByRole('dialog')
    .getByRole('button', { name: 'Delete' })
    .click();

  await expect(
    page.getByRole('cell', { name: 'case-40', exact: true }),
  ).toBeVisible();
  await expect(pager).toContainText('21–40 of 40');
});

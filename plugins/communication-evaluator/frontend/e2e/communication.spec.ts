import {
  expect,
  mockApi,
  problem,
  submission,
  test,
} from '../../../../packages/web/e2e/api';

// The communication namespace as the server describes it for a problem: the
// fields of this plugin's `plugin.toml` an admin sets.
const COMMUNICATION_SCHEMA = {
  type: 'object',
  title: 'Communication',
  properties: {
    num_processes: {
      type: 'integer',
      title: 'Number of Contestant Processes',
      default: 1,
      minimum: 1,
      maximum: 10,
    },
    communication_mode: {
      type: 'string',
      title: 'Communication Mode',
      enum: ['redirect', 'fifo_args'],
      'x-enum-titles': ['Standard input and output', 'FIFO paths as arguments'],
      default: 'redirect',
    },
    manager_protocol: {
      type: 'string',
      title: 'Manager Protocol',
      enum: ['cms', 'testlib'],
      'x-enum-titles': ['CMS manager', 'testlib interactor'],
      default: 'cms',
    },
    manager_language: {
      type: 'string',
      title: 'Manager Language',
      default: 'cpp',
    },
  },
};

// An admin sets a problem's communication settings from its editor: the
// manager protocol reads as its titles, the manager language is picked from
// the languages the judges offer, and saving sends what was chosen.
test('an admin sets a communication problem to judge with a testlib interactor', async ({
  page,
}) => {
  await mockApi(page, 'admin', {
    plugins: ['communication-evaluator', 'standard-languages'],
  });
  const saved: unknown[] = [];
  await page.route('**/api/v1/problems/3/config', (route) =>
    route.fulfill({
      json: [
        {
          plugin_id: 'communication-evaluator',
          namespace: 'communication',
          description: 'Communication evaluator settings',
          config: {},
          config_withheld: false,
          json_schema: COMMUNICATION_SCHEMA,
          enabled: null,
          position: 0,
          updated_at: null,
        },
      ],
    }),
  );
  await page.route('**/api/v1/problems/3/config/cascade**', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.route(
    '**/api/v1/problems/3/config/communication-evaluator/communication',
    (route) => {
      if (route.request().method() === 'PUT') {
        saved.push(route.request().postDataJSON());
      }
      return route.fulfill({
        json: {
          plugin_id: 'communication-evaluator',
          namespace: 'communication',
          config: saved.at(-1) ?? {},
          config_withheld: false,
          position: 0,
        },
      });
    },
  );

  await page.goto('/problems');
  await page.getByRole('button', { name: 'Actions' }).first().click();
  await page.getByRole('menuitem', { name: 'Edit' }).click();
  await page.getByRole('button', { name: 'Edit settings' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('Manager Protocol')).toBeVisible();

  const protocol = dialog.getByRole('combobox', { name: 'Manager Protocol' });
  await expect(
    protocol.getByRole('option', { name: 'testlib interactor' }),
  ).toHaveCount(1);
  await protocol.selectOption('testlib');
  await dialog.getByRole('button', { name: 'Save' }).click();

  await expect.poll(() => saved.length).toBe(1);
  expect(saved[0]).toMatchObject({
    config: { manager_protocol: 'testlib' },
  });
});

// A contestant reads what the manager said about each test of a
// communication problem, and the score it gave, beside the verdict.
test("a contestant reads the manager's message for each test", async ({
  page,
}) => {
  await mockApi(page, 'contestant', {
    plugins: ['communication-evaluator'],
  });
  // A practice submission, which the host's own result view shows.
  const detail = {
    ...submission(1, 2, 'WrongAnswer'),
    contest_id: null,
    problem_id: 1,
    files: [{ filename: 'main.cpp', content: 'int main() {}' }],
    result: {
      verdict: 'WrongAnswer',
      score: 50,
      time_used: 5,
      memory_used: 2048,
      compile_output: null,
      error_code: null,
      error_message: null,
      judged_at: '2026-06-01T09:59:00Z',
      judgement_id: 1,
      test_case_pagination: { page: 1, per_page: 20, total: 1, total_pages: 1 },
      test_case_results: [
        {
          id: 1,
          test_case_id: 1,
          verdict: 'WrongAnswer',
          score: 50,
          time_used: 5,
          memory_used: 2048,
          checker_output: 'correct, but 40 queries is over 20',
          stdout: null,
          stderr: null,
          input: null,
          expected_output: null,
        },
      ],
    },
  };
  await page.route('**/api/v1/submissions/1', (route) =>
    route.fulfill({ json: detail }),
  );
  await page.route('**/api/v1/submissions/1/judgements/1?**', (route) =>
    route.fulfill({
      json: {
        id: 1,
        config_issues: false,
        test_case_results: detail.result.test_case_results,
        test_case_pagination: detail.result.test_case_pagination,
      },
    }),
  );
  await page.route('**/api/v1/problems/1', (route) =>
    route.fulfill({
      json: { ...problem(1), problem_type: 'communication' },
    }),
  );

  await page.goto('/submissions/1');
  await page.getByRole('button', { name: 'Show details' }).click();
  await expect(
    page.getByText('correct, but 40 queries is over 20'),
  ).toBeVisible();
});

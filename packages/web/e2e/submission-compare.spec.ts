import {
  cursorPage,
  expect,
  mockApi,
  NOW,
  openFilters,
  type Page,
  submission,
  test,
} from './api';

// Staff compare two of a contestant's attempts on one problem: from the
// submission's page (the previous attempt offered first), or by picking two
// rows of the contest's submissions. The view diffs their source and steps
// through the attempts in order.

const FIRST = `#include <bits/stdc++.h>
using namespace std;

int main() {
  int n;
  cin >> n;
  vector<int> a(n);
  for (auto &x : a) cin >> x;
  int best = 0;
  for (int i = 0; i < n; i++)
    for (int j = i; j < n; j++) {
      int s = 0;
      for (int k = i; k <= j; k++) s += a[k];
      best = max(best, s);
    }
  cout << best << endl;
}
`;

const SECOND = `#include <bits/stdc++.h>
using namespace std;

int main() {
  int n;
  cin >> n;
  vector<long long> a(n);
  for (auto &x : a) cin >> x;
  long long best = 0, cur = 0;
  for (int i = 0; i < n; i++) {
    cur = max(0LL, cur + a[i]);
    best = max(best, cur);
  }
  cout << best << endl;
}
`;

// Alice's three attempts on problem 2 (ids 10, 13, 16), newest first.
const ATTEMPTS = [16, 13, 10].map((id, i) => ({
  ...submission(id, 2, ['Accepted', 'WrongAnswer', 'TimeLimitExceeded'][i]),
  problem_id: 2,
  problem_title: 'Maximum Subarray',
  // Minutes into the contest, in submit order.
  created_at: new Date(NOW - (40 - id) * 60_000).toISOString(),
}));

function detail(id: number) {
  const row = ATTEMPTS.find((a) => a.id === id)!;
  return {
    ...row,
    files: [{ filename: 'main.cpp', content: id === 10 ? FIRST : SECOND }],
    result: {
      verdict: row.verdict,
      score: row.score,
      time_used: row.time_used,
      memory_used: row.memory_used,
      compile_output: null,
      error_message: null,
      judged_at: row.created_at,
      judgement_id: id,
      test_case_results: [],
      test_case_pagination: { page: 1, per_page: 20, total: 0, total_pages: 0 },
    },
  };
}

async function mockAttempts(page: Page) {
  const listed: URL[] = [];
  await page.route(/\/api\/v1\/contests\/1\/submissions\?/, (route) => {
    const url = new URL(route.request().url());
    listed.push(url);
    return route.fulfill({ json: cursorPage(ATTEMPTS) });
  });
  await page.route(/\/api\/v1\/submissions\/(10|13|16)$/, (route) => {
    const id = Number(new URL(route.request().url()).pathname.split('/').pop());
    return route.fulfill({ json: detail(id) });
  });
  await page.route(/\/api\/v1\/submissions\/(10|13|16)\/judgements$/, (route) =>
    route.fulfill({ json: [] }),
  );
  return listed;
}

test('staff compare a submission with the previous attempt and step through the rest', async ({
  page,
}) => {
  // Monaco reports an error from the diff editor's teardown if its models
  // are disposed before it.
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => {
    if (message.type() === 'error' && message.text().includes('TextModel')) {
      errors.push(message.text());
    }
  });
  await mockApi(page, 'admin');
  const listed = await mockAttempts(page);

  await page.goto('/contests/1/submissions/13');
  await page.getByRole('button', { name: 'Compare code' }).click();
  const previous = page.getByRole('button', { name: /#10.*Previous/ });
  await expect(previous).toBeVisible();
  // The picker lists the same contestant's attempts on the same problem.
  const asked = listed.at(-1)!;
  expect(asked.searchParams.get('user_id')).toBe('2');
  expect(asked.searchParams.get('problem_id')).toBe('2');
  await previous.click();

  await expect(page).toHaveURL(
    /\/contests\/1\/submissions\/compare\?a=10&b=13$/,
  );
  await expect(page.getByRole('region', { name: 'Left side' })).toContainText(
    '#10',
  );
  await expect(page.getByRole('region', { name: 'Right side' })).toContainText(
    '#13',
  );
  await expect(page.getByText(/^\d+ changes?$/)).toBeVisible();
  // The pair stepper sits beside Back, its full wording on the label.
  await expect(page.getByLabel('Attempts 1 and 2 of 3')).toHaveText('1–2 / 3');
  await expect(page.getByRole('button', { name: 'Older pair' })).toBeDisabled();

  await page.getByRole('button', { name: 'Newer pair' }).click();
  await expect(page).toHaveURL(/compare\?a=13&b=16$/);
  // The same source on both sides says so.
  await expect(page.getByText('No differences')).toBeVisible();

  // Icon buttons say what they do on hover.
  await page.getByRole('button', { name: 'Swap sides' }).hover();
  await expect(page.getByRole('tooltip')).toHaveText('Swap sides');
  await page.getByRole('button', { name: 'Swap sides' }).click();
  await expect(page).toHaveURL(/compare\?a=16&b=13$/);
  await expect(page.getByText('No differences')).toBeVisible();

  // Stepping and swapping replace the history entry, so Back leaves the
  // comparison for the page it was opened from, and the diff goes away
  // cleanly.
  await page.getByRole('link', { name: 'Back' }).click();
  await expect(page).toHaveURL(/\/contests\/1\/submissions\/13$/);
  await expect(
    page.getByRole('button', { name: 'Compare code' }),
  ).toBeVisible();
  expect(errors).toEqual([]);
});

test('staff search for a submission to compare with', async ({ page }) => {
  await mockApi(page, 'admin');
  const listed = await mockAttempts(page);

  await page.goto('/contests/1/submissions/compare?a=13');
  const search = page.getByRole('textbox', { name: 'Search submissions' });
  await search.fill('alice');
  await expect(page.getByText('Matching submissions')).toBeVisible();
  // A search stays on this problem unless told otherwise.
  await expect.poll(() => listed.at(-1)?.searchParams.get('q')).toBe('alice');
  expect(listed.at(-1)!.searchParams.get('problem_id')).toBe('2');
  await page.getByRole('button', { name: 'All problems' }).click();
  await expect
    .poll(() => listed.at(-1)?.searchParams.has('problem_id'))
    .toBe(false);

  // A typed id opens that submission directly.
  await search.fill('#16');
  await page.getByRole('button', { name: 'Compare #16' }).click();
  await expect(page).toHaveURL(/compare\?a=13&b=16$/);
});

test('staff pick two rows of the contest submissions to compare', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockAttempts(page);

  await page.goto('/contests/1/submissions');
  await page.getByRole('button', { name: 'Compare', exact: true }).click();
  await expect(page.getByText('Pick 2 submissions')).toBeVisible();
  for (const id of [16, 13, 10]) {
    await page
      .getByRole('checkbox', { name: `Toggle selection for submission #${id}` })
      .click();
  }
  // A third pick replaces the oldest, so the last two clicks are compared.
  await expect(
    page.getByRole('checkbox', { name: 'Toggle selection for submission #16' }),
  ).not.toBeChecked();
  await page
    .getByRole('button', { name: 'Compare', exact: true })
    .last()
    .click();
  await expect(page).toHaveURL(/compare\?a=10&b=13$/);
});

test('a contestant sees no compare action', async ({ page }) => {
  await mockApi(page, 'contestant');
  await page.goto('/contests/1/submissions/1');
  await expect(page.getByText('#1', { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Compare code' })).toHaveCount(
    0,
  );
});

test('staff compare code formatted, so a program squeezed onto one line diffs as code', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await mockAttempts(page);
  // Attempt 16 is attempt 13's program packed onto one line.
  const packed =
    '#include <bits/stdc++.h>\nusing namespace std;\n\nint main(){int n;cin>>n;vector<long long>a(n);for(auto&x:a)cin>>x;long long best=0,cur=0;for(int i=0;i<n;i++){cur=max(0LL,cur+a[i]);best=max(best,cur);}cout<<best<<endl;}\n';
  await page.route(/\/api\/v1\/submissions\/16$/, (route) =>
    route.fulfill({
      json: {
        ...detail(16),
        files: [{ filename: 'main.cpp', content: packed }],
      },
    }),
  );

  await page.goto('/contests/1/submissions/compare?a=13&b=16');
  const views = page.getByRole('group', { name: 'Show code' });
  // Formatted by default: the same program, however it was laid out.
  await expect(
    views.getByRole('button', { name: 'Formatted' }),
  ).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByText('No differences')).toBeVisible();

  await views.getByRole('button', { name: 'As submitted' }).click();
  await expect(page.getByText(/^\d+ changes?$/)).toBeVisible();
});

test('staff narrow the contest submissions and the picker by verdict', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const listed = await mockAttempts(page);

  await page.goto('/contests/1/submissions');
  await openFilters(page);
  await page.getByRole('button', { name: 'All verdicts' }).click();
  await page.getByRole('menuitem', { name: 'Wrong Answer' }).click();
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await expect(page).toHaveURL(/verdict=WrongAnswer/);
  await expect
    .poll(() => listed.at(-1)?.searchParams.get('verdict'))
    .toBe('WrongAnswer');

  // A verdict alone lists every submission with it on this problem.
  await page.goto('/contests/1/submissions/compare?a=13');
  await page.getByRole('button', { name: 'All verdicts' }).click();
  await page.getByRole('menuitem', { name: 'Time Limit Exceeded' }).click();
  await expect(page.getByText('Matching submissions')).toBeVisible();
  await expect
    .poll(() => listed.at(-1)?.searchParams.get('verdict'))
    .toBe('TimeLimitExceeded');
  expect(listed.at(-1)!.searchParams.get('problem_id')).toBe('2');
  expect(listed.at(-1)!.searchParams.has('q')).toBe(false);
});

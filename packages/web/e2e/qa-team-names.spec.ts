import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW } from './api';

const at = (minutesAgo: number) =>
  new Date(NOW - minutesAgo * 60_000).toISOString();

const LONG_TEAM =
  '清华大学计算机系超长队伍名称测试队之我们一定能AC所有题目 Very Long Team Name';

function question(
  id: number,
  username: string,
  displayName: string,
  content: string,
  extra: Record<string, unknown> = {},
) {
  return {
    id,
    contest_id: 1,
    author_id: 100 + id,
    author_name: username,
    author_display_name: displayName,
    content,
    clarification_type: 'question',
    recipient_id: null,
    recipient_name: null,
    recipient_display_name: null,
    is_public: false,
    replies: [],
    resolved: false,
    resolved_at: null,
    resolved_by: null,
    resolved_by_name: null,
    problem_id: null,
    claimed_by: null,
    claimed_by_name: null,
    claimed_at: null,
    created_at: at(id * 3),
    updated_at: at(id * 3),
    ...extra,
  };
}

const TEAM_QUESTIONS = [
  question(
    1,
    'thupc543',
    LONG_TEAM,
    '题面的样例，当p=4或5时，给出的策略不就区分不了了吗',
    {
      replies: [
        {
          id: 11,
          author_id: 101,
          author_name: 'thupc543',
          author_display_name: LONG_TEAM,
          content: '补充：是指样例 2。',
          is_public: false,
          created_at: at(2),
        },
      ],
    },
  ),
  question(2, 'thupc250', '北京大学 Wings', 'C++ 提供的版本是啥？'),
  question(3, 'thupc287', 'thupc287', '请求解释样例1中第7组数据'),
  question(4, 'thupc185', '', '能上网查单词吗'),
];

async function openDesk(page: Page) {
  await mockApi(page, 'admin');
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
    route.fulfill({ json: { data: TEAM_QUESTIONS } }),
  );
  await page.goto('/contests/1/QA');
}

// The judges' desk names each asker by team name and account id. A long team
// name gives way, cut short, and the id beside it stays whole on one line.
test('the Q&A desk shows a long team name beside a whole account id', async ({
  page,
}) => {
  await openDesk(page);
  const list = page.getByRole('region', { name: 'Questions' });
  const row = list.getByRole('listitem').filter({ hasText: 'thupc543' });
  await expect(row.getByText(LONG_TEAM)).toBeVisible();
  const id = row.getByText('thupc543', { exact: true });
  await expect(id).toBeVisible();
  const idBox = (await id.boundingBox())!;
  const rowBox = (await row.boundingBox())!;
  expect(idBox.x + idBox.width).toBeLessThanOrEqual(rowBox.x + rowBox.width);
  expect(idBox.height).toBeLessThan(24);
  // A team named as its id, or not named, shows the id once.
  await expect(list.getByText('thupc287', { exact: true })).toHaveCount(1);
  await expect(list.getByText('thupc185', { exact: true })).toHaveCount(1);
  // The page never scrolls sideways.
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - window.innerWidth,
  );
  expect(overflow).toBeLessThanOrEqual(0);
});

test('the Q&A desk finds a question by its team name', async ({ page }) => {
  await openDesk(page);
  const list = page.getByRole('region', { name: 'Questions' });
  await page.getByRole('textbox', { name: 'Search' }).fill('Wings');
  await expect(list.getByText('thupc250', { exact: true })).toBeVisible();
  await expect(list.getByText('thupc543', { exact: true })).toHaveCount(0);
});

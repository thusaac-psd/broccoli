import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW } from './api';

const at = (minutesAgo: number) =>
  new Date(NOW - minutesAgo * 60_000).toISOString();

const TEAM = 'Peking Wings';

const thread = (id: number, extra: Record<string, unknown>) => ({
  id,
  contest_id: 1,
  author_id: 101,
  author_name: 'team1',
  author_display_name: TEAM,
  content: `Question ${id}`,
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
  problem_id: 1,
  claimed_by: null,
  claimed_by_name: null,
  claimed_at: null,
  created_at: at(30),
  updated_at: at(30),
  ...extra,
});

const reply = (id: number, author: 'team' | 'judge', content: string) => ({
  id,
  author_id: author === 'team' ? 101 : 1,
  author_name: author === 'team' ? 'team1' : 'admin',
  author_display_name: author === 'team' ? TEAM : 'Admin',
  content,
  is_public: false,
  created_at: at(5),
});

async function serve(
  page: Page,
  viewer: 'admin' | 'contestant',
  data: unknown[],
) {
  await mockApi(page, viewer);
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
    route.fulfill({ json: { data } }),
  );
  await page.route(/\/api\/v1\/contests\/1\/participants$/, (route) =>
    route.fulfill({
      json: [
        {
          contest_id: 1,
          user_id: 101,
          username: 'team1',
          display_name: TEAM,
          registered_at: at(600),
          room: 'Hall B',
          seat: 'B12',
          is_deleted: false,
          members: [],
        },
      ],
    }),
  );
}

// A contestant who answers a judge's message waits for a judge like one who
// asked, and the judge sees where they sit.
test('a reply to a judge message waits on the desk', async ({ page }) => {
  await serve(page, 'admin', [
    thread(1, {
      clarification_type: 'direct_message',
      author_id: 1,
      author_name: 'admin',
      author_display_name: 'Admin',
      recipient_id: 101,
      recipient_name: 'team1',
      recipient_display_name: TEAM,
      content: 'Please turn your screen brightness down.',
      replies: [reply(11, 'team', 'The screen is broken, please come.')],
    }),
  ]);
  await page.goto('/contests/1/QA?id=1');
  // On a phone the open thread takes the list's place.
  const list = page.getByRole('region', { name: 'Questions' });
  if (await list.isVisible()) {
    await expect(
      list.getByText('The screen is broken, please come.'),
    ).toBeVisible();
  }
  const open = page.getByRole('region', { name: 'Selected question' });
  await expect(open.getByText('The contestant wrote back')).toBeVisible();
  await expect(open.getByText('Hall B · B12')).toBeVisible();
  await expect(
    open.getByRole('button', { name: 'Mark resolved' }),
  ).toBeVisible();
});

// Reading the problem before answering keeps the answer half written.
test('a begun answer is there after a look at the problem', async ({
  page,
}) => {
  await serve(page, 'admin', [thread(1, {})]);
  await page.goto('/contests/1/QA?id=1');
  const answer = page.getByRole('textbox', { name: 'Write your answer' });
  await answer.fill('The input is sorted, see');
  await page
    .getByRole('region', { name: 'Selected question' })
    .getByRole('link', { name: /^A\. / })
    .click();
  await expect(page).toHaveURL(/\/contests\/1\/problems\/1/);
  await page.goBack();
  await expect(answer).toHaveValue('The input is sorted, see');
});

// A resolved question is reopened by writing what is still unclear, so the
// judges never find an open question with nothing new in it.
test('a contestant writes again on a resolved question', async ({ page }) => {
  await serve(page, 'contestant', [
    thread(1, {
      author_id: 2,
      resolved: true,
      resolved_at: at(4),
      resolved_by: 1,
      resolved_by_name: 'admin',
      replies: [reply(11, 'judge', 'Read the statement.')],
    }),
  ]);
  const sent: unknown[] = [];
  await page.route(
    /\/api\/v1\/contests\/1\/clarifications\/1\/reply$/,
    async (route) => {
      sent.push(route.request().postDataJSON());
      await route.fulfill({ json: thread(1, {}) });
    },
  );
  await page.goto('/contests/1/QA?id=1');
  await page
    .getByPlaceholder('Still unclear? Write again to reopen it…')
    .fill('Which part of it?');
  await expect(page.getByRole('button', { name: 'Reopen' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await expect
    .poll(() => sent)
    .toEqual([expect.objectContaining({ content: 'Which part of it?' })]);
});

// A reply's visibility is changed from the menu beside it, opened by touch
// or from the keyboard.
test('a reply’s actions open and change who sees it', async ({ page }) => {
  await serve(page, 'admin', [
    thread(1, { replies: [reply(11, 'judge', 'Yes, it is sorted.')] }),
  ]);
  await page.goto('/contests/1/QA?id=1');
  const actions = page
    .getByRole('region', { name: 'Selected question' })
    .getByRole('listitem')
    .filter({ hasText: 'Yes, it is sorted.' })
    .getByRole('button', { name: 'Actions' });
  await actions.click();
  await expect(page.getByRole('menuitem')).toHaveCount(1);
  await page.keyboard.press('Escape');
  await actions.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('menuitem')).toHaveCount(1);
});

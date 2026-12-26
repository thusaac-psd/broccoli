import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW, runClockUntil } from './api';

const ANNOUNCEMENT = {
  id: 7,
  contest_id: 1,
  author_id: 1,
  author_name: 'admin',
  content: 'Problem B: the limit on n is 10^5, not 10^6.',
  clarification_type: 'announcement',
  recipient_id: null,
  recipient_name: null,
  is_public: true,
  replies: [],
  resolved: false,
  resolved_at: null,
  resolved_by: null,
  resolved_by_name: null,
  problem_id: null,
  claimed_by: null,
  claimed_by_name: null,
  claimed_at: null,
  created_at: new Date(NOW).toISOString(),
  updated_at: new Date(NOW).toISOString(),
};

// An announcement reaches every contestant on whatever page of the contest
// they are: a popup they must dismiss, and a badge on the Q&A link until
// they open it.
// On a phone the sidebar is a closed sheet, so the badge is on the button
// that opens it.
test('an announcement posted while a contestant is on a problem page pops up and is badged until Q&A is open', async ({
  page,
}) => {
  const badge = page.getByRole('status', { name: '1 new' });
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let posted = false;
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
    route.fulfill({
      headers: { date: new Date(NOW).toUTCString() },
      json: { data: posted ? [ANNOUNCEMENT] : [] },
    }),
  );
  await page.goto('/contests/1/problems/1');
  await expect(
    page.getByRole('heading', { name: 'Sum of Two Integers' }).first(),
  ).toBeVisible();
  await expect(badge).toBeHidden();

  posted = true;
  await runClockUntil(
    page,
    () =>
      expect(
        page.getByRole('dialog').getByText(ANNOUNCEMENT.content),
      ).toBeVisible({
        timeout: 500,
      }),
    { stepMs: 10_000, steps: 12 },
  );
  await expect(
    page.getByRole('dialog').getByText('New announcement'),
  ).toBeVisible();
  // The popup holds the page until it is dismissed; the badge stays after.
  await page.getByRole('button', { name: 'Got it' }).click();
  await expect(page.getByRole('dialog')).toBeHidden();
  await expect(badge).toBeVisible();

  await page.goto('/contests/1/qa');
  await expect(page.getByText(ANNOUNCEMENT.content).first()).toBeVisible();
  await expect(badge).toBeHidden();
});

// A runner on a contest page is mid-task: an announcement reaches them as a
// toast that fades, never the popup that holds the page.
test('an announcement reaches a runner as a toast, not a popup', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin');
  await page.route('**/api/v1/auth/refresh', (route) =>
    route.fulfill({
      headers: { date: new Date(NOW).toUTCString() },
      json: {
        token: 'e2e',
        expires_in: 300,
        id: 3,
        username: 'runner',
        display_name: 'Runner',
        roles: ['runner'],
        permissions: ['contest:assist'],
      },
    }),
  );
  let posted = false;
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) =>
    route.fulfill({
      headers: { date: new Date(NOW).toUTCString() },
      json: { data: posted ? [ANNOUNCEMENT] : [] },
    }),
  );
  await page.goto('/contests/1');
  await expect(
    page.getByRole('heading', { name: 'Spring Training Contest 2026' }),
  ).toBeVisible();

  posted = true;
  await runClockUntil(
    page,
    () =>
      expect(page.getByText(ANNOUNCEMENT.content)).toBeVisible({
        timeout: 500,
      }),
    // Short steps: the toast fades on this clock too.
    { stepMs: 1_000, steps: 120 },
  );
  await expect(page.getByRole('dialog')).toHaveCount(0);
});

const QUESTION = {
  ...ANNOUNCEMENT,
  id: 8,
  author_id: 2,
  author_name: 'alice',
  content: 'Is the input sorted?',
  clarification_type: 'question',
  is_public: false,
};
const answer = (id: number, content: string) => ({
  id,
  author_id: 1,
  author_name: 'admin1',
  author_display_name: 'admin1',
  content,
  is_public: false,
  created_at: new Date(NOW).toISOString(),
});

/** Serves `data()` as contest 1's clarifications; returns how often it was asked. */
async function serve(page: Page, data: () => unknown[]) {
  let asked = 0;
  await page.route(/\/api\/v1\/contests\/1\/clarifications(\?|$)/, (route) => {
    asked += 1;
    return route.fulfill({
      headers: { date: new Date(NOW).toUTCString() },
      json: { data: data() },
    });
  });
  return () => asked;
}

const popup = (page: Page) =>
  page.getByRole('dialog').getByText(ANNOUNCEMENT.content);

const untilPopup = (page: Page) =>
  runClockUntil(page, () => expect(popup(page)).toBeVisible({ timeout: 500 }), {
    stepMs: 10_000,
    steps: 12,
  });

// The popup lands on someone typing: their next keys go to no button, and
// closing it puts them back where they were.
test('an announcement does not take the keys of someone typing', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let posted = false;
  await serve(page, () => (posted ? [QUESTION, ANNOUNCEMENT] : [QUESTION]));
  await page.goto('/contests/1/qa?id=8');
  const box = page.getByRole('textbox', { name: /reply/i });
  await box.fill('One more thing');

  // From here the clock moves only by these short steps, so the keys below
  // are pressed within a moment of the popup, however slow the machine.
  await page.clock.pauseAt(NOW + 60_000);
  posted = true;
  await page.clock.runFor(4_000);
  await runClockUntil(
    page,
    () => expect(popup(page)).toBeVisible({ timeout: 200 }),
    { stepMs: 400, steps: 60 },
  );
  await page.keyboard.press('Enter');
  await page.keyboard.press('Space');
  await page.keyboard.press('Escape');
  await expect(popup(page)).toBeVisible();

  await page.clock.runFor(1_000);
  await page.keyboard.press('Escape');
  await expect(popup(page)).toHaveCount(0);
  await page.clock.runFor(1_000);
  await expect(box).toBeFocused();
  await expect(box).toHaveValue('One more thing');
});

test('an announcement stays up across a reload until it is dismissed, in every tab', async ({
  page,
  context,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let posted = false;
  const data = () => (posted ? [ANNOUNCEMENT] : []);
  await serve(page, data);
  await page.goto('/contests/1');
  await expect(page.getByText('Practice round.')).toBeVisible();
  posted = true;
  await untilPopup(page);

  await page.reload();
  await expect(popup(page)).toBeVisible();
  const other = await context.newPage();
  await mockApi(other, 'contestant');
  await serve(other, data);
  await other.goto('/contests/1');
  await expect(popup(other)).toBeVisible();

  await other.getByRole('button', { name: 'Got it' }).click();
  await expect(popup(other)).toHaveCount(0);
  await expect(popup(page)).toHaveCount(0);
});

// The Q&A page is seen to have shown a thread only when it listed or opened
// it: a filter that hides an answer leaves it on the badge.
test('an answer the Q&A page does not list stays on the badge', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let answered = false;
  await serve(page, () => [
    ANNOUNCEMENT,
    { ...QUESTION, replies: answered ? [answer(31, 'No.')] : [] },
  ]);
  const badge = page.getByRole('status', { name: '1 new' });
  await page.goto('/contests/1/qa?view=announcements');
  await expect(page.getByText(ANNOUNCEMENT.content).first()).toBeVisible();
  await expect(badge).toBeHidden();

  answered = true;
  await runClockUntil(page, () => expect(badge).toBeVisible({ timeout: 500 }), {
    stepMs: 5_000,
    steps: 12,
  });
  await page.getByRole('button', { name: /^All/ }).click();
  await expect(badge).toBeHidden();
});

// Having opened a thread says nothing of an answer that comes to it later.
test('an answer to a thread opened before gets a dot of its own', async ({
  page,
}) => {
  test.skip(page.viewportSize()!.width < 768, 'an open thread hides the list');
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let answered = false;
  await serve(page, () => [
    { ...QUESTION, replies: answered ? [answer(31, 'No.')] : [] },
    ANNOUNCEMENT,
  ]);
  const dot = page.getByRole('img', { name: 'New' });
  await page.goto('/contests/1/qa?id=8');
  await expect(page.getByRole('textbox', { name: /reply/i })).toBeVisible();
  await page.getByRole('button', { name: /limit on n/ }).click();
  await expect(page).toHaveURL(/id=7/);
  await expect(dot).toHaveCount(0);

  answered = true;
  await runClockUntil(page, () => expect(dot).toBeVisible({ timeout: 500 }), {
    stepMs: 5_000,
    steps: 12,
  });
  await page.getByRole('button', { name: /input sorted/ }).click();
  await expect(dot).toHaveCount(0);
});

// A newer thread takes the top of the list, not the pane being written in.
test('a newer thread does not replace the one a reply is being written in', async ({
  page,
}) => {
  test.skip(page.viewportSize()!.width < 768, 'a phone opens no thread');
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let published = false;
  await serve(page, () => [
    ...(published
      ? [
          {
            ...QUESTION,
            id: 9,
            author_id: null,
            author_name: null,
            content: 'Can n be 1?',
            is_public: true,
            replies: [{ ...answer(40, 'Yes.'), is_public: true }],
            created_at: new Date(NOW + 60_000).toISOString(),
          },
        ]
      : []),
    { ...QUESTION, replies: [answer(31, 'No.')] },
  ]);
  await page.goto('/contests/1/qa');
  const box = page.getByRole('textbox', { name: /reply/i });
  await box.fill('Then which order');
  published = true;
  await runClockUntil(
    page,
    () => expect(page.getByText('Can n be 1?')).toBeVisible({ timeout: 500 }),
    { stepMs: 5_000, steps: 12 },
  );
  await expect(box).toHaveValue('Then which order');
  // A judge is named by the role, never by the name they sign in with.
  await expect(page.getByText('admin1')).toHaveCount(0);
});

// In the background no stream is open, and the tab's title is all someone
// working in another program sees.
test('the title counts what arrives while the browser is in the background', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant');
  let posted = false;
  const asked = await serve(page, () => (posted ? [ANNOUNCEMENT] : []));
  await page.goto('/contests/1');
  await expect(page.getByText('Practice round.')).toBeVisible();
  await expect.poll(asked).toBeGreaterThan(0);
  await expect(page).not.toHaveTitle(/^\(/);

  await page.evaluate(() => {
    Object.defineProperty(document, 'visibilityState', { value: 'hidden' });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  posted = true;
  const before = asked();
  await runClockUntil(
    page,
    () => expect(page).toHaveTitle(/^\(1\) /, { timeout: 500 }),
    { stepMs: 20_000, steps: 6 },
  );
  expect(asked() - before).toBeLessThanOrEqual(2);
});

test('someone who does not take part reads why they cannot ask', async ({
  page,
}) => {
  await mockApi(page, 'contestant', {
    pluginRoutes: [
      [
        'GET',
        /^\/contests\/1\/me$/,
        () => ({
          contest_id: 1,
          user_id: 2,
          is_registered: false,
          start_offset_seconds: 0,
        }),
      ],
    ],
  });
  await page.goto('/contests/1/qa');
  await expect(
    page.getByText('Register for this contest to ask questions.'),
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Ask question' }),
  ).toBeDisabled();
});

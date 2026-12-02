import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW } from './api';

// A contest with thousands of participants: the integrity review's lists
// show a page at a time and say how to see the rest.
const at = (minutes: number) => new Date(NOW + minutes * 60_000).toISOString();

const people = Array.from({ length: 160 }, (_, i) => ({
  id: 100 + i,
  username: `user_${i}`,
  display_name: `Contestant ${i}`,
  is_deleted: false,
  is_participant: true,
}));

const shared = (i: number, n: number) => ({
  kind: 'shared_address',
  address: `10.${n}.${i}.1`,
  others: [people[(i + n) % people.length].id],
});

const flagged = people.slice(0, 120).map((p, i) => ({
  user_id: p.id,
  flags: [shared(i, 1), shared(i, 2), shared(i, 3), shared(i, 4)],
}));

const review = {
  contest_id: 1,
  window_from: at(-180),
  window_to: at(180),
  participant_count: 5000,
  flagged,
  shared_addresses: [
    ...Array.from({ length: 40 }, (_, i) => ({
      address: `10.1.${i}.1`,
      user_ids: [people[i].id, people[i + 1].id],
      user_count: 2,
      shared_network: false,
    })),
    {
      address: '10.20.0.1',
      user_ids: people.slice(0, 50).map((p) => p.id),
      user_count: 140,
      shared_network: true,
    },
  ],
  people,
  small_group_max: 4,
};

const timeline = {
  contest_id: 1,
  user: people[0],
  window_from: at(-180),
  window_to: at(180),
  events: Array.from({ length: 30 }, (_, i) => ({
    id: i + 1,
    kind: 'signed_in',
    session_id: i + 1,
    via: 'password',
    client_addr: `10.9.0.${i}`,
    user_agent:
      'Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0',
    at: at(-170 + i),
  })),
  submissions: Array.from({ length: 900 }, (_, i) => ({
    id: 1000 + i,
    problem_id: 1,
    problem_label: 'A',
    problem_title: 'Apples',
    language: 'cpp',
    status: 'Judged',
    verdict: 'WrongAnswer',
    score: null,
    client_addr: `10.9.0.${i % 30}`,
    session_id: (i % 30) + 1,
    at: at(-120 + i * 0.25),
  })),
  questions: [],
  truncated: false,
  flags: flagged[0].flags,
  people,
};

async function serveLongReview(page: Page) {
  await mockApi(page, 'admin');
  // Registered after the mock API, so it answers these calls first.
  await page.route('**/api/v1/contests/1/activity**', (route) => {
    const path = new URL(route.request().url()).pathname;
    return route.fulfill({
      json: path.endsWith('/activity') ? review : timeline,
    });
  });
}

test('the overview pages a long list of leads and addresses', async ({
  page,
}) => {
  await serveLongReview(page);
  await page.goto('/contests/1/integrity');

  const leads = page.getByRole('link', { name: 'Timeline' });
  await expect(leads).toHaveCount(25);
  // Three leads a row, the rest behind the row's timeline.
  await expect(page.getByText('1 more lead')).toHaveCount(25);
  await page.getByRole('button', { name: 'Show 25 more' }).first().click();
  await expect(leads).toHaveCount(50);
  await page.getByRole('button', { name: 'Show all 70' }).click();
  await expect(leads).toHaveCount(120);

  // Ten shared addresses, then the button for the next ten.
  await expect(page.getByRole('link', { name: 'Compare the two' })).toHaveCount(
    10,
  );
  // A shared network lists six names and folds the rest.
  await page.getByText(/1 shared network/).click();
  await expect(
    page.getByRole('button', { name: 'and 134 more' }),
  ).toBeVisible();
});

test('a long timeline renders a page at a time inside its own scroll', async ({
  page,
}) => {
  await serveLongReview(page);
  await page.goto('/contests/1/integrity/100');

  const entries = page.locator('ol > li');
  await expect(entries).toHaveCount(200);
  await expect(
    page.getByRole('button', { name: 'Show 200 more' }),
  ).toBeVisible();
  // Six devices of thirty until asked for the rest.
  await expect(page.getByText('Still signed in')).toHaveCount(6);
  await page.getByRole('button', { name: 'Show all 24' }).click();
  await expect(page.getByText('Still signed in')).toHaveCount(30);
});

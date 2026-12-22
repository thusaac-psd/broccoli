import { expect, type Page, test } from '@playwright/test';

import { mockApi, NOW, pageOf } from './api';

// A contest with thousands of participants: every list of the integrity
// review asks the server for one page at a time.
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

const smallGroups = Array.from({ length: 40 }, (_, i) => ({
  address: `10.1.${i}.1`,
  user_ids: [people[i].id, people[i + 1].id],
  user_count: 2,
  shared_network: false,
}));

const network = {
  address: '10.20.0.1',
  user_ids: people.slice(0, 5).map((p) => p.id),
  user_count: 140,
  shared_network: true,
};

const summary = {
  contest_id: 1,
  window_from: at(-180),
  window_to: at(180),
  participant_count: 5000,
  flagged_count: flagged.length,
  flag_counts: {
    concurrent_addresses: 0,
    shared_address: flagged.length,
    failed_sign_ins: 0,
    session_revoked: 0,
  },
  shared_address_count: smallGroups.length,
  shared_network_count: 1,
  small_group_max: 4,
};

const devices = Array.from({ length: 30 }, (_, i) => ({
  number: i + 1,
  session_id: i + 1,
  via: 'password',
  user_agent:
    'Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0',
  signed_in_at: at(-170 + i),
  ended_at: null,
  ended_how: null,
  addresses: [`10.9.0.${i}`],
  submissions: 30,
}));

const contestant = {
  contest_id: 1,
  user: people[0],
  window_from: at(-180),
  window_to: at(180),
  flags: flagged[0].flags,
  people,
  devices,
};

const entries = [
  ...devices.map((d) => ({
    type: 'event',
    user_id: people[0].id,
    id: d.number,
    kind: 'signed_in',
    session_id: d.session_id,
    via: 'password',
    client_addr: d.addresses[0],
    user_agent: d.user_agent,
    at: d.signed_in_at,
  })),
  ...Array.from({ length: 900 }, (_, i) => ({
    type: 'submission',
    user_id: people[0].id,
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
];

/** The timeline requests the page made, by their query. */
async function serveLongReview(page: Page): Promise<URLSearchParams[]> {
  const timelineRequests: URLSearchParams[] = [];
  await mockApi(page, 'admin');
  // Registered after the mock API, so it answers these calls first.
  await page.route('**/api/v1/contests/1/activity**', (route) => {
    const url = new URL(route.request().url());
    const path = url.pathname.replace(/^.*\/activity/, '');
    switch (path) {
      case '':
        return route.fulfill({ json: summary });
      case '/flagged':
        return route.fulfill({ json: { ...pageOf(flagged, url), people } });
      case '/addresses':
        return route.fulfill({
          json: {
            ...pageOf(
              url.searchParams.get('networks') === 'true'
                ? [network]
                : smallGroups,
              url,
            ),
            people,
          },
        });
      case '/timeline': {
        timelineRequests.push(url.searchParams);
        const shown = url.searchParams.get('address')
          ? entries.filter(
              (e) => e.client_addr === url.searchParams.get('address'),
            )
          : entries;
        const paged = pageOf(shown, url, 100);
        return route.fulfill({
          json: { ...paged, previous_at: null, focus_index: null },
        });
      }
      case '/overlap':
        return route.fulfill({ json: { addresses: [], solves: [] } });
      case '/address':
        return route.fulfill({ json: pageOf(people.slice(0, 140), url) });
      case '/999':
        return route.fulfill({
          status: 404,
          json: { code: 'NOT_FOUND', message: 'User not found' },
        });
      default:
        return route.fulfill({ json: contestant });
    }
  });
  return timelineRequests;
}

test('the overview asks the server for each page of leads and IPs', async ({
  page,
}) => {
  await serveLongReview(page);
  await page.goto('/contests/1/integrity');

  const open = page.getByRole('link', { name: 'Open' });
  await expect(open).toHaveCount(25);
  await expect(page.getByText('1–25 of 120')).toBeVisible();
  // Three flags a row, the rest behind the row's link.
  await expect(page.getByText('+1 more')).toHaveCount(25);
  await page.getByRole('button', { name: 'Next' }).click();
  await expect(page.getByText('26–50 of 120')).toBeVisible();
  await expect(page.getByText('Contestant 25', { exact: true })).toBeVisible();

  await page.getByRole('tab', { name: /Shared IPs/ }).click();
  await expect(page.getByRole('link', { name: 'Compare' })).toHaveCount(25);
  await expect(page.getByText('1–25 of 40')).toBeVisible();

  // A shared network names five and pages through the rest on the server.
  await page.getByRole('tab', { name: /Shared networks/ }).click();
  await page.getByRole('button', { name: 'and 135 more' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('1–25 of 140')).toBeVisible();
  await dialog.getByRole('button', { name: 'Next' }).click();
  await expect(
    dialog.getByText('Contestant 25', { exact: true }),
  ).toBeVisible();
});

test('a long timeline pages on the server and filters by IP', async ({
  page,
}) => {
  const requests = await serveLongReview(page);
  await page.goto('/contests/1/integrity/100');

  const rows = page.locator('ol > li[data-key]');
  await expect(rows).toHaveCount(100);
  await expect(page.getByText('1–100 of 930')).toBeVisible();
  await page.getByRole('button', { name: 'Next' }).click();
  await expect(page.getByText('101–200 of 930')).toBeVisible();
  expect(requests.at(-1)?.get('page')).toBe('2');

  // Six devices of thirty until asked for more.
  await expect(
    page.locator('aside').getByText('Device 7', { exact: true }),
  ).toHaveCount(0);
  await page
    .locator('aside')
    .getByRole('button', { name: /Show .* more/ })
    .first()
    .click();
  await expect(
    page.locator('aside').getByText('Device 7', { exact: true }),
  ).toBeVisible();

  // An IP narrows the timeline on the server and starts at page 1.
  await page
    .getByRole('button', { name: 'Show only 10.9.0.3' })
    .first()
    .click();
  expect(requests.at(-1)?.get('address')).toBe('10.9.0.3');
  expect(requests.at(-1)?.get('page')).toBe('1');
  await expect(rows).toHaveCount(31);
});

test('comparing with an account that is not found says so', async ({
  page,
}) => {
  await serveLongReview(page);
  await page.goto('/contests/1/integrity/100?with=999');
  await expect(page.getByText('Account not found')).toBeVisible();
});

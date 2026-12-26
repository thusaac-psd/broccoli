import {
  expect,
  mockApi,
  type MockRoute,
  NOW,
  test,
} from '../../../../packages/web/e2e/api';
import type { Venue } from '../src/contract.gen';
import { feeds } from './data';
import { studio } from './studio';

// The staff's overview of a contest names the broadcast's gear that went
// quiet among what needs attention, and leads to where it is put right.

const venue = (seenMsAgo: number): Venue => ({
  version: 0,
  plan: { groups: [] },
  screens: [
    {
      id: 4,
      name: 'Left projector',
      group: 'hall',
      item: null,
      code: null,
      paired_at_ms: NOW - 3_600_000,
      seen_at_ms: NOW - seenMsAgo,
      report: null,
      agent: null,
      key_id: 9,
      key_waiting: false,
    },
  ],
});

const relay = (heard_secs_ago: number | null): MockRoute[] => [
  studio('GET /feeds', () => feeds({ relay_url: 'http://10.0.0.5:8889' })),
  studio('GET /relay/feeds', () => ({
    heard_secs_ago,
    addresses: [],
    up: 0,
    expected: 0,
    teams: [],
  })),
];

const lines = /relay|venue screen/i;

test('a contest overview leads to the relay and the screens gone quiet', async ({
  page,
}) => {
  await mockApi(page, 'admin', {
    plugins: ['studio'],
    pluginRoutes: [...relay(90), studio('GET /venue', () => venue(60_000))],
  });
  await page.goto('/contests/1');
  const main = page.getByRole('main');
  await expect(main.getByRole('link', { name: lines })).toHaveText([
    'Media relay silent: team feeds are down',
    '1 venue screen silentLeft projector',
  ]);
  await main.getByRole('link', { name: /relay/ }).click();
  await expect(page).toHaveURL(/\/contests\/1\/studio\/setup\?tab=feeds$/);
  await expect(page.getByRole('tab', { name: 'Team feeds' })).toHaveAttribute(
    'aria-selected',
    'true',
  );
});

test('a broadcast that runs well needs nobody', async ({ page }) => {
  await mockApi(page, 'admin', {
    plugins: ['studio'],
    pluginRoutes: [...relay(1), studio('GET /venue', () => venue(5_000))],
  });
  const read = [
    page.waitForResponse(/\/relay\/feeds$/),
    page.waitForResponse(/\/venue$/),
  ];
  await page.goto('/contests/1');
  await Promise.all(read);
  await expect(
    page.getByRole('heading', { name: 'Needs attention' }),
  ).toBeVisible();
  await expect(
    page.getByRole('main').getByRole('link', { name: lines }),
  ).toHaveCount(0);
});

import {
  expect,
  mockApi,
  NOW,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import { STATIONS } from './routes';

// The print queue page, checked as every page is.
for (const theme of ['light', 'dark']) {
  test(`admin /contests/:id/print (${theme})`, async ({ page }, info) => {
    await checkPage(page, info, {
      viewer: 'admin',
      path: '/contests/1/print',
      theme,
      served: { plugins: ['print'] },
    });
  });
}

const UNAVAILABLE = {
  status: 503,
  json: { code: 'SERVICE_UNAVAILABLE', message: 'unavailable' },
};

// A queue that cannot be loaded says so, with a retry: it never shows as
// empty, and it never stays loading while the server keeps failing.
test('the print queue with its backend down says it could not load the jobs', async ({
  page,
}) => {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.route('**/api/v1/p/print/**', (route) =>
    route.fulfill(UNAVAILABLE),
  );
  await page.goto('/contests/1/print');
  await expect(
    page.getByRole('heading', { name: 'Print queue' }),
  ).toBeVisible();

  // A busy server is waited out: six retries, at most 16 s apart.
  await runClockUntil(page, () =>
    expect(page.getByRole('button', { name: 'Retry' })).toBeVisible({
      timeout: 500,
    }),
  );
  await expect(page.getByText('No print jobs')).toHaveCount(0);
});

// The staff's view of the printers: what each printed, which one is stalled
// and why, and one button that hands its jobs to the others.
test('a stalled printer leads the printers, and one button sends its jobs back to the queue', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  const asked: string[] = [];
  await page.route('**/api/v1/p/print/**/admin/jobs?**', (route) => {
    const url = new URL(route.request().url());
    asked.push(url.search);
    const held = url.searchParams.get('status') === 'printing';
    return route.fulfill({
      json: {
        data: held
          ? [
              {
                id: 7,
                contest_id: 1,
                user_id: 2,
                username: 'alice',
                display_name: 'Alice',
                problem_label: 'A',
                submission_id: 3,
                language: 'cpp',
                filename: 'main.cpp',
                pages_est: 1,
                pages: null,
                target_printer: null,
                status: 'printing',
                actions: ['cancel', 'reprint'],
                claimed_by: 'global/desk',
                claimed_printer: 'hp-2',
                error: null,
                created_at: Math.floor(NOW / 1000) - 900,
                claimed_at: Math.floor(NOW / 1000) - 800,
                printed_at: null,
              },
            ]
          : [],
        pagination: { page: 1, per_page: 25, total: 0, total_pages: 1 },
      },
    });
  });
  const reprinted: string[] = [];
  await page.route('**/api/v1/p/print/**/admin/jobs/*/reprint', (route) => {
    reprinted.push(new URL(route.request().url()).pathname);
    return route.fulfill({ json: {} });
  });
  await page.goto('/contests/1/print');

  const printers = page
    .getByRole('region', { name: 'Printers' })
    .getByRole('listitem');
  await expect(printers).toHaveCount(2);
  await expect(printers.first()).toContainText('hp-2');
  await expect(printers.first()).toContainText('Stalled 4 minutes ago');
  await expect(printers.first()).toContainText('media-jam');
  await expect(printers.last()).toContainText('120 pages');
  await expect(printers.last()).toContainText('40 jobs');
  await expect(page.getByText('3 jobs waiting')).toBeVisible();

  await printers
    .first()
    .getByRole('button', { name: 'Move 1 job to another printer' })
    .click();
  await expect(page.getByText('1 job is back in the queue')).toBeVisible();
  expect(reprinted).toHaveLength(1);
  expect(reprinted[0]).toMatch(/\/admin\/jobs\/7\/reprint$/);
  expect(asked.some((q) => q.includes('printer=hp-2'))).toBe(true);

  // A printer's name narrows the job list to it.
  await printers.last().getByRole('button', { name: 'hp-1' }).click();
  await expect.poll(() => asked.at(-1)).toContain('printer=hp-1');
});

test('rooms no station serves are named, and a station with no rooms serves them all', async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  await page.route('**/api/v1/p/print/**/admin/stations?**', (route) =>
    route.fulfill({
      json: {
        ...STATIONS,
        data: [
          { ...STATIONS.data[0], rooms: ['Hall A'] },
          { ...STATIONS.data[0], name: 'global/annex', printers: [] },
        ],
        unserved_rooms: ['Hall C'],
      },
    }),
  );
  await page.goto('/contests/1/print');
  await expect(page.getByRole('alert')).toContainText(
    'No station prints for Hall C',
  );

  await page.getByRole('tab', { name: 'Stations' }).click();
  const stations = page.getByRole('tabpanel').getByRole('listitem');
  await expect(stations).toHaveCount(2);
  await expect(stations.first()).toContainText('Hall A');
  await expect(stations.last()).toContainText('All rooms');
});

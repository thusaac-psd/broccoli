import {
  expect,
  mockApi,
  NOW,
  type Page,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { checkPage } from '../../../../packages/web/e2e/page-check';
import type { JobRow, PinRequest } from '../src/contract.gen';
import { PRINT_JOB, STATIONS } from './routes';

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

// The page is one contest's: it asks for that contest's jobs and printers,
// never every contest's.
test('the print queue asks only for its own contest', async ({ page }) => {
  await mockApi(page, 'admin', { plugins: ['print'] });
  const asked = new Set<string | null>();
  const read = new Set<string>();
  page.on('request', (request) => {
    const url = new URL(request.url());
    if (!/^\/api\/v1\/p\/print\/.*\/admin\//.test(url.pathname)) return;
    read.add(url.pathname.split('/').at(-1)!);
    asked.add(url.searchParams.get('contest_id'));
  });
  await page.goto('/contests/1/print');
  await expect(page.getByRole('region', { name: 'Printers' })).toBeVisible();
  await expect.poll(() => [...read].sort()).toEqual(['jobs', 'stations']);
  expect([...asked]).toEqual(['1']);
});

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
                ...PRINT_JOB,
                id: 7,
                status: 'printing',
                actions: ['cancel', 'reprint'],
                claimed_by: 'global/desk',
                claimed_printer: 'hp-2',
                may_be_printed: true,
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
          {
            ...STATIONS.data[0],
            rooms: ['Hall A', 'Hall 9'],
            empty_rooms: ['Hall 9'],
          },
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
  await expect(stations.first()).toContainText('No contestant sits in Hall 9');
  await expect(stations.last()).toContainText('All rooms');
});

/** The queue holding `jobs`; answers what was asked of it. */
async function openQueue(
  page: Page,
  jobs: Partial<JobRow>[],
  stations: Partial<typeof STATIONS> = {},
) {
  await mockApi(page, 'admin', { plugins: ['print'] });
  const asked: URLSearchParams[] = [];
  await page.route('**/api/v1/p/print/**/admin/jobs?**', (route) => {
    asked.push(new URL(route.request().url()).searchParams);
    return route.fulfill({
      json: {
        data: jobs.map((job, i) => ({ ...PRINT_JOB, id: i + 1, ...job })),
        pagination: {
          page: 1,
          per_page: 25,
          total: jobs.length,
          total_pages: 1,
        },
      },
    });
  });
  await page.route('**/api/v1/p/print/**/admin/stations?**', (route) =>
    route.fulfill({ json: { ...STATIONS, ...stations } }),
  );
  const moved: { path: string; body: PinRequest | null }[] = [];
  await page.route('**/api/v1/p/print/**/admin/jobs/*/*', (route) => {
    moved.push({
      path: new URL(route.request().url()).pathname.replace(/.*\/jobs/, ''),
      body: route.request().postDataJSON() as PinRequest | null,
    });
    return route.fulfill({ json: { ok: true } });
  });
  await page.goto('/contests/1/print');
  return { asked, moved };
}

const FAILED: Partial<JobRow> = {
  status: 'failed',
  actions: ['cancel', 'reprint', 'pin'],
};

// A second copy is printed only after a person was told there may be a first.
test('a failed job says why, and asks before it prints again only if it may be on paper', async ({
  page,
}) => {
  const { moved } = await openQueue(page, [
    { ...FAILED, error: 'render error: bad font' },
    { ...FAILED, error: 'stuck in hp-1', may_be_printed: true },
  ]);
  await expect(page.getByText('render error: bad font')).toBeVisible();
  await expect(page.getByText('May be on paper')).toHaveCount(1);
  const reprint = page.getByRole('button', { name: 'Reprint' });
  await reprint.first().click();
  await expect.poll(() => moved.map((m) => m.path)).toEqual(['/1/reprint']);

  await reprint.last().click();
  const dialog = page.getByRole('dialog', { name: 'Reprint' });
  await expect(dialog).toContainText('may already be on paper');
  expect(moved).toHaveLength(1);
  await dialog.getByRole('button', { name: 'Reprint' }).click();
  await expect.poll(() => moved.at(-1)?.path).toBe('/2/reprint');

  // Sending it to another printer prints it again just the same.
  await page.getByRole('combobox', { name: 'Pin to printer' }).last().click();
  await page.getByRole('option', { name: 'hp-1' }).click();
  const pin = page.getByRole('dialog', { name: 'Pin to printer' });
  await expect(pin).toContainText('may already be on paper');
  await pin.getByRole('button', { name: 'Pin to printer' }).click();
  await expect
    .poll(() => moved.at(-1))
    .toEqual({
      path: '/2/pin',
      body: { target: { station: 'global/desk', printer: 'hp-1' } },
    });
});

test('jobs moved together say how many may be on paper already', async ({
  page,
}) => {
  await openQueue(page, [FAILED, { ...FAILED, may_be_printed: true }]);
  await page
    .getByRole('checkbox', { name: 'Select every row on this page' })
    .click();
  const bar = page.getByRole('region', { name: 'Selection' });
  await bar.getByRole('button', { name: 'Reprint' }).click();
  await expect(page.getByRole('dialog', { name: 'Reprint' })).toContainText(
    '1 of them may already be on paper',
  );
});

test('jobs no station takes are named by room and sent to a printer that works', async ({
  page,
}) => {
  const { moved } = await openQueue(page, [], {
    unserved_rooms: ['Hall B'],
    unserved_jobs: [
      { room: 'Hall B', jobs: 2, job_ids: [4, 6] },
      { room: null, jobs: 1, job_ids: [9] },
    ],
  });
  const rooms = page
    .getByRole('list', { name: 'Jobs no printer takes' })
    .getByRole('listitem');
  await expect(rooms).toHaveCount(2);
  await expect(rooms.first()).toContainText('Hall B · 2 jobs waiting');
  await expect(rooms.last()).toContainText('No room · 1 job waiting');
  await expect(page.getByRole('alert')).toHaveCount(0);

  await rooms.first().getByRole('combobox').click();
  await expect(page.getByRole('option')).toHaveText(['hp-1']);
  await page.getByRole('option', { name: 'hp-1' }).click();
  await expect(page.getByText('2 jobs sent to hp-1')).toBeVisible();
  const target = { station: 'global/desk', printer: 'hp-1' };
  expect(moved).toEqual([
    { path: '/4/pin', body: { target } },
    { path: '/6/pin', body: { target } },
  ]);
});

test('two printers of one name are told apart, and a pin shows in the row', async ({
  page,
}) => {
  const [desk] = STATIONS.data;
  const main = [{ ...desk.printers[0], name: 'main' }];
  const { asked } = await openQueue(
    page,
    [{ target_station: 'global/hall', target_printer: 'main' }],
    {
      data: [
        { ...desk, printers: main },
        { ...desk, name: 'global/hall', printers: main },
      ],
    },
  );
  const row = page.getByRole('row').last();
  await expect(row.getByLabel('Pinned')).toBeVisible();
  await expect(row).toContainText('global/hall');
  await row.getByRole('combobox', { name: 'Pin to printer' }).click();
  await expect(page.getByRole('option')).toHaveText([
    'Any printer',
    'global/desk / main',
    'global/hall / main',
  ]);
  await page.keyboard.press('Escape');

  await page
    .getByRole('region', { name: 'Printers' })
    .getByRole('button', { name: 'main' })
    .last()
    .click();
  await expect.poll(() => asked.at(-1)?.get('station')).toBe('global/hall');
  expect(asked.at(-1)?.get('printer')).toBe('main');
});

test('a runner picks a room once: this browser remembers it for the contest', async ({
  page,
}) => {
  const { asked } = await openQueue(page, [{}], {
    rooms: ['Hall 1', 'Hall 10'],
  });
  const room = page.getByRole('combobox', { name: 'Room' });
  await expect(room).toHaveText('All rooms');
  await room.click();
  await page.getByRole('option', { name: 'Hall 1', exact: true }).click();
  await expect.poll(() => asked.at(-1)?.get('room')).toBe('Hall 1');
  asked.length = 0;
  await page.reload();
  await expect(room).toHaveText('Hall 1');
  await expect.poll(() => asked.at(-1)?.get('room')).toBe('Hall 1');
});

test('a phone reads a job and works it without scrolling sideways', async ({
  page,
}, info) => {
  test.skip(info.project.name !== 'phone', 'the phone layout');
  await openQueue(page, [
    {
      ...FAILED,
      seat: 'B-117',
      room: 'Experiment Building, Hall B',
      display_name: 'Harbin Institute of Technology, The Third Team',
      filename: 'a_rather_long_name_for_a_solution.cpp',
      error: "printer 'main' in trouble: media-jam-error",
      claimed_by: 'global/experiment-building',
      claimed_printer: 'hp-laserjet-1',
    },
  ]);
  const row = page.getByRole('row').last();
  await expect(row).toContainText('B-117');
  for (const part of [
    row.getByText('Experiment Building, Hall B'),
    row.getByText('Harbin Institute of Technology, The Third Team'),
    row.getByText('Failed'),
    row.getByText('media-jam-error'),
    row.getByRole('button', { name: 'Reprint' }),
    row.getByRole('combobox', { name: 'Pin to printer' }),
  ]) {
    const box = await part.boundingBox();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(390);
  }
  const table = page.locator('div:has(> table)');
  expect(
    await table.evaluate((el) => el.scrollWidth - el.clientWidth),
  ).toBeLessThanOrEqual(0);
});

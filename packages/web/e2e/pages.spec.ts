import { expect, test } from '@playwright/test';

import {
  contest,
  frontendPlugins,
  listed,
  mockApi,
  NOW,
  type Viewer,
} from './api';
import fixturePlugin from './fixture-plugin.json' with { type: 'json' };
import { APP_NAME, checkPage } from './page-check';

// The pages each kind of visitor opens, checked in both themes: no WCAG A/AA
// violation axe can find, a name in the browser tab, the document language
// of the UI, nothing wider than a phone screen, and no request the server
// would refuse.
const PAGES: Record<Viewer, string[]> = {
  guest: ['/', '/login', '/register'],
  admin: [
    '/admin',
    '/admin/system',
    '/admin/plugins',
    '/admin/submissions',
    '/admin/users',
    '/admin/dlq',
    '/contests',
    '/problems',
    '/problems/1',
    '/contests/1',
    '/contests/1/problems/1',
    '/contests/1/submissions',
    '/contests/1/rankings',
    '/contests/1/qa',
    '/contests/1/integrity',
    '/contests/1/integrity/2',
    '/contests/1/report',
    '/submissions/1',
    // A system error shows the operator's diagnostics.
    '/submissions/5',
  ],
  contestant: [
    '/contests/1',
    '/contests/1/problems/2',
    '/contests/1/submissions',
    '/contests/2',
    // An outage withholds the verdict: its badge says why, at length.
    '/submissions/4',
  ],
};

// The core's pages opened with every plugin that has a frontend loaded
// (found by its manifest's `[web]`): no plugin's slot breaks a host page. A
// plugin's own pages are checked in its own browser checks
// (`plugins/<plugin>/frontend/e2e`).
const PLUGIN_PAGES: Record<Viewer, string[]> = {
  guest: [],
  admin: ['/admin/plugins', '/contests/1/rankings', '/contests/1/report'],
  contestant: ['/contests/1/rankings', '/contests/1/problems/2'],
};

const CASES = [
  ...(Object.entries(PAGES) as [Viewer, string[]][]).flatMap(
    ([viewer, paths]) =>
      paths.map((path) => ({ viewer, path, plugins: [] as string[] })),
  ),
  ...(Object.entries(PLUGIN_PAGES) as [Viewer, string[]][]).flatMap(
    ([viewer, paths]) =>
      paths.map((path) => ({ viewer, path, plugins: frontendPlugins() })),
  ),
];

for (const { viewer, path, plugins } of CASES) {
  for (const theme of ['light', 'dark']) {
    const name = `${viewer} ${path}${plugins.length ? ' with plugins' : ''}`;
    test(`${name} (${theme})`, async ({ page }, info) => {
      await checkPage(page, info, {
        viewer,
        path,
        theme,
        served: { plugins },
      });
    });
  }
}

test('a contest whose plugin is disabled says so on every page', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  const notice =
    'Results and submissions paused: contest plugin alpha-rules is disabled.';

  await page.goto('/contests/3');
  await expect(page.getByText(notice)).toBeVisible();
  await expect(
    page.getByRole('link', { name: 'Unavailable', exact: true }),
  ).toBeVisible();

  await page.goto('/contests/3/problems/1');
  await expect(page.getByText(notice).first()).toBeVisible();
  await expect(page.getByRole('button', { name: /submit/i })).toHaveCount(0);
  // The withheld title and limits are not shown as placeholders.
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('A');
  await expect(page.getByText('—', { exact: true })).toHaveCount(0);

  await page.goto('/contests/3/rankings');
  await expect(page.getByText(notice)).toBeVisible();
  await expect(page.getByText('This contest has no scoreboard')).toHaveCount(0);

  await page.goto('/contests/3/submissions');
  await expect(
    page
      .getByText('Result unavailable: contest plugin alpha-rules is disabled')
      .first(),
  ).toBeVisible();
});

test('a guest asking for a scoreboard is asked to sign in', async ({
  page,
}) => {
  await mockApi(page, 'guest');
  await page.goto('/contests/1/rankings');
  await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible();
  await expect(page.getByText('This contest has no scoreboard')).toHaveCount(0);
});

test('the document language and title follow the UI locale', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  await page.goto('/admin/plugins');
  await expect(page.locator('html')).toHaveAttribute('lang', 'zh-CN');
  await expect(page).toHaveTitle(/^(\(\d+\) )?插件管理 · /);
});

// A reader whose browser prefers Chinese gets the Chinese UI before picking
// anything; once they pick a language, the pick wins over the browser.
test.describe('a zh-CN browser', () => {
  test.use({ locale: 'zh-CN' });

  test('gets the Chinese UI until the user picks a language', async ({
    page,
  }) => {
    await mockApi(page, 'admin');
    await page.goto('/admin/plugins');
    await expect(page.locator('html')).toHaveAttribute('lang', 'zh-CN');
    await expect(page).toHaveTitle(/^(\(\d+\) )?插件管理 · /);
  });

  test('keeps the language the user picked', async ({ page }) => {
    await mockApi(page, 'admin');
    await page.addInitScript(() =>
      localStorage.setItem('broccoli-locale', 'en'),
    );
    await page.goto('/admin/plugins');
    await expect(page.locator('html')).toHaveAttribute('lang', 'en');
    await expect(page).toHaveTitle(/^(\(\d+\) )?Plugins · /);
  });
});

test('switching the UI locale switches the document language and title', async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'the sidebar is a sheet there');
  await mockApi(page, 'admin');
  await page.goto('/admin/plugins');
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await page.getByRole('button', { name: 'English' }).click();
  await page.getByRole('menuitem', { name: '中文' }).click();
  await expect(page.locator('html')).toHaveAttribute('lang', 'zh-CN');
  await expect(page).toHaveTitle(/^(\(\d+\) )?插件管理 · /);
});

// A sidebar too tall for the window scrolls down only: collapsed to icons,
// the room its scrollbar takes must not start a sideways one. The browser
// draws that scrollbar in the theme's colours.
for (const theme of ['light', 'dark'] as const) {
  test(`the collapsed sidebar scrolls only vertically (${theme})`, async ({
    page,
  }, info) => {
    test.skip(info.project.name === 'phone', 'the sidebar is a sheet there');
    await page.setViewportSize({ width: 1280, height: 320 });
    await page.addInitScript((t) => localStorage.setItem('theme', t), theme);
    await mockApi(page, 'admin');
    await page.goto('/contests/1');
    await page.getByRole('button', { name: 'Collapse sidebar' }).click();
    const content = page.locator('[data-sidebar="content"]').first();
    await expect(content).toBeVisible();
    const box = await content.evaluate((el) => ({
      scrollsDown: el.scrollHeight > el.clientHeight,
      overflowX: getComputedStyle(el).overflowX,
      scheme: getComputedStyle(document.documentElement).colorScheme,
    }));
    expect(box.scrollsDown).toBe(true);
    expect(box.overflowX).toBe('hidden');
    expect(box.scheme).toBe(theme);
  });
}

test('the user list marks an account without a password', async ({ page }) => {
  await mockApi(page, 'admin');
  await page.goto('/admin/users');
  const alice = page.getByRole('row').filter({ hasText: 'alice' });
  await expect(alice.getByText('No password set')).toBeVisible();
  const admin = page.getByRole('row').filter({ hasText: 'Admin' });
  await expect(admin.getByText('No password set')).toHaveCount(0);
});

test('a closed registration offers no sign-up and names its page closed', async ({
  page,
}) => {
  await mockApi(page, 'guest', { registrationOpen: false });
  await page.goto('/');
  await expect(page.getByRole('link', { name: 'Sign in' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Sign up' })).toHaveCount(0);

  await page.goto('/login');
  await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Sign up' })).toHaveCount(0);

  await page.goto('/register');
  await expect(page).toHaveTitle(`Registration closed · ${APP_NAME}`);
  await expect(page.getByText('Registration closed')).toBeVisible();
});

test('an open registration offers signing up', async ({ page }) => {
  await mockApi(page, 'guest');
  await page.goto('/login');
  await expect(page.getByRole('link', { name: 'Sign up' })).toBeVisible();
  await page.goto('/register');
  await expect(page).toHaveTitle(`Create account · ${APP_NAME}`);
});

// The DLQ summary has a card per total and per message type, however many
// there are: at every width each row of cards fills the summary, so no card
// is left alone at the end, and every label fits its card.
for (const width of [390, 768, 1024, 1280, 1536, 1920]) {
  test(`the DLQ summary fills its rows at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await mockApi(page, 'admin');
    await page.route(/\/api\/v1\/dlq\/stats$/, (route) =>
      route.fulfill({
        json: {
          total_unresolved: 3,
          total_resolved: 1,
          unresolved_by_message_type: {
            operation_task: 1,
            stuck_submission: 1,
            stuck_code_run: 0,
            stuck_submission_judgement: 1,
            hook_event: 0,
          },
          unresolved_by_error_code: {},
        },
      }),
    );
    await page.goto('/admin/dlq');
    const summary = page.getByTestId('dlq-stats-summary');
    await expect(summary.getByText('Undelivered hook events')).toBeVisible();
    const layout = await summary.evaluate((element) => {
      const box = element.getBoundingClientRect();
      const cards = Array.from(element.children, (card) => {
        const rect = card.getBoundingClientRect();
        const label = card.querySelector('dt');
        return {
          top: Math.round(rect.top),
          left: rect.left,
          right: rect.right,
          fits: !label || label.scrollWidth <= label.clientWidth,
        };
      });
      return { left: box.left, right: box.right, cards };
    });
    expect(layout.cards).toHaveLength(7);
    for (const card of layout.cards) expect(card.fits).toBe(true);
    const rows = new Map<number, typeof layout.cards>();
    for (const card of layout.cards) {
      rows.set(card.top, [...(rows.get(card.top) ?? []), card]);
    }
    for (const row of rows.values()) {
      expect(Math.min(...row.map((c) => c.left))).toBeCloseTo(layout.left, 0);
      expect(Math.max(...row.map((c) => c.right))).toBeCloseTo(layout.right, 0);
    }
  });
}

// A plugin failing on a server says why in the reader's language, from the
// failure's status; the server's own words stay as secondary detail.
test('a plugin failing on a server says why in the UI language, with the raw error as detail', async ({
  page,
}) => {
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  await mockApi(page, 'admin');
  const raw = 'Plugin not found: sample-plugin';
  await page.route(/\/api\/v1\/admin\/plugins$/, (route) =>
    route.fulfill({
      json: [
        {
          ...fixturePlugin,
          fleet: {
            state: 'failed',
            replicas_total: 2,
            replicas_loaded: 1,
            replicas_failed: 1,
            replicas: [
              fixturePlugin.fleet.replicas[0],
              {
                server_id: 'server-2',
                status: 'not_installed',
                error: raw,
                up_to_date: true,
                retry_at: null,
                version: null,
              },
            ],
          },
        },
      ],
    }),
  );
  await page.goto('/admin/plugins');
  const card = page.getByText('在 server-2 上找不到该插件的文件。');
  await expect(card).toBeVisible();
  await expect(card).toHaveAttribute('title', `server-2: ${raw}`);
  await expect(page.getByText(raw)).toHaveCount(0);
});

// The card names the servers a plugin fails on, never "this server": the
// server that answered may be one it runs on.
test('a plugin failing on other servers names each of them by status', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  const replica = (server_id: string, status: string, error: string) => ({
    server_id,
    status,
    error,
    up_to_date: true,
    retry_at: null,
    version: null,
  });
  await page.route(/\/api\/v1\/admin\/plugins$/, (route) =>
    route.fulfill({
      json: [
        {
          ...fixturePlugin,
          fleet: {
            state: 'failed',
            replicas_total: 4,
            replicas_loaded: 1,
            replicas_failed: 3,
            replicas: [
              fixturePlugin.fleet.replicas[0],
              replica('server-2', 'failed', 'init() trapped'),
              replica('server-3', 'failed', 'init() trapped'),
              replica('server-4', 'not_installed', 'Plugin not found'),
            ],
          },
        },
      ],
    }),
  );
  await page.goto('/admin/plugins');
  const card = page.getByText(
    "It failed to load or start on server-2 and server-3. The plugin's files could not be found on server-4.",
  );
  await expect(card).toBeVisible();
  await expect(page.getByText(/this server/)).toHaveCount(0);
});

test('the home page pages through every contest on the server, never a capped first fetch', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  const all = Array.from({ length: 130 }, (_, i) =>
    listed(contest(1000 + i, `Weekly Round ${i + 1}`, -60, 240, 'running')),
  );
  const asked: number[] = [];
  await page.route('**/api/v1/contests?**', (route) => {
    const url = new URL(route.request().url());
    const pageNo = Number(url.searchParams.get('page') ?? '1');
    const perPage = Number(url.searchParams.get('per_page') ?? '20');
    asked.push(perPage);
    return route.fulfill({
      json: {
        data: all.slice((pageNo - 1) * perPage, pageNo * perPage),
        pagination: {
          page: pageNo,
          per_page: perPage,
          total: all.length,
          total_pages: Math.ceil(all.length / perPage),
        },
      },
    });
  });
  await page.goto('/');
  await expect(page.getByText('Weekly Round 1', { exact: true })).toBeVisible();
  await expect(page.getByText('Weekly Round 21', { exact: true })).toHaveCount(
    0,
  );
  await page
    .getByRole('navigation', { name: 'Pagination' })
    .getByRole('button', { name: 'Next' })
    .click();
  await expect(
    page.getByText('Weekly Round 21', { exact: true }),
  ).toBeVisible();
  expect(Math.max(...asked)).toBeLessThanOrEqual(20);
});

test('the home page keeps its contest page in the URL and searches titles on the server', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  const all = Array.from({ length: 130 }, (_, i) =>
    listed(contest(1000 + i, `Weekly Round ${i + 1}`, -60, 240, 'running')),
  );
  const searched: string[] = [];
  await page.route('**/api/v1/contests?**', (route) => {
    const url = new URL(route.request().url());
    const pageNo = Number(url.searchParams.get('page') ?? '1');
    const perPage = Number(url.searchParams.get('per_page') ?? '20');
    const search = url.searchParams.get('search') ?? '';
    if (search) searched.push(search);
    const matching = all.filter((c) =>
      c.title.toLowerCase().includes(search.toLowerCase()),
    );
    return route.fulfill({
      json: {
        data: matching.slice((pageNo - 1) * perPage, pageNo * perPage),
        pagination: {
          page: pageNo,
          per_page: perPage,
          total: matching.length,
          total_pages: Math.ceil(matching.length / perPage),
        },
      },
    });
  });
  await page.goto('/');
  await page
    .getByRole('navigation', { name: 'Pagination' })
    .getByRole('button', { name: 'Next' })
    .click();
  await expect(page).toHaveURL(/[?&]page=2/);
  await page.getByRole('link', { name: /Weekly Round 21\b/ }).click();
  await expect(page).toHaveURL(/\/contests\/1020/);
  await page.goBack();
  await expect(
    page.getByText('Weekly Round 21', { exact: true }),
  ).toBeVisible();

  await page
    .getByRole('searchbox', { name: 'Search by title or ID' })
    .fill('round 130');
  await expect(
    page.getByText('Weekly Round 130', { exact: true }),
  ).toBeVisible();
  await expect(page.getByText('Weekly Round 21', { exact: true })).toHaveCount(
    0,
  );
  expect(searched).toContain('round 130');

  await page
    .getByRole('searchbox', { name: 'Search by title or ID' })
    .fill('no such round');
  await expect(page.getByText('No results found.')).toBeVisible();
});

test('the home page asks for running contests first and lists the end a pause moved', async ({
  page,
}) => {
  await mockApi(page, 'contestant');
  const paused = {
    ...listed(contest(1000, 'Paused Round', -60, 60, 'running')),
    timeline: {
      ends_at: new Date(NOW + 90 * 60_000).toISOString(),
      paused_since: new Date(NOW - 5 * 60_000).toISOString(),
      closes_at: new Date(NOW + 90 * 60_000).toISOString(),
    },
  };
  const others = [listed(contest(1001, 'Another Round', 60, 240, 'upcoming'))];
  const sorts: (string | null)[] = [];
  await page.route('**/api/v1/contests?**', (route) => {
    sorts.push(new URL(route.request().url()).searchParams.get('sort_by'));
    const data = [paused, ...others];
    return route.fulfill({
      json: {
        data,
        pagination: { page: 1, per_page: 20, total: 2, total_pages: 1 },
      },
    });
  });
  await page.goto('/');
  const row = page.getByRole('link', { name: /Paused Round/ });
  await expect(row).toBeVisible();
  await expect(row.locator('time').nth(1)).toHaveAttribute(
    'datetime',
    paused.timeline.ends_at,
  );
  expect(sorts).toContain('phase');
  expect(sorts).not.toContain('start_time');
});

// The pages staff work from come before the problem set and the admin menu,
// so a laptop shows them without scrolling the sidebar.
test('a contest lists its staff pages above its problems and the admin menu', async ({
  page,
}, info) => {
  test.skip(info.project.name === 'phone', 'the sidebar is a sheet there');
  await page.setViewportSize({ width: 1280, height: 800 });
  await mockApi(page, 'admin');
  await page.goto('/contests/1');
  const sidebar = page.locator('[data-sidebar="content"]').first();
  const top = async (href: string) =>
    (await sidebar.locator(`a[href="${href}"]`).boundingBox())!.y;
  await expect(
    sidebar.locator('a[href="/contests/1/problems/1"]'),
  ).toBeVisible();
  const staff = await top('/contests/1/report');
  const problems = await top('/contests/1/problems/1');
  expect(staff).toBeLessThan(problems);
  expect(problems).toBeLessThan(await top('/admin/users'));
});

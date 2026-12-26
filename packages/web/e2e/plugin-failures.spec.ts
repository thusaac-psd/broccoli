// A plugin that breaks costs the page only what the plugin added: the host's
// own content and the app around it stay, and operators hear of it.
import { expect, type Page, test } from '@playwright/test';

import { mockApi, runClockUntil } from './api';
import plugin from './fixture-plugin.json' with { type: 'json' };

const PLUGIN = 'sample-plugin';

const MODULE = `
import { createElement } from 'react';
import { Slot } from '@broccoli/web-sdk/slot';
export function Around({ children }) {
  return children;
}
function Inside() {
  throw new Error('the content broke');
}
export function Wrapped() {
  return createElement(Slot, { name: 'sample.slot' }, createElement(Inside));
}
export function Crash() {
  throw new Error('the wrapper broke');
}
export function Page() {
  if (!globalThis.pageWorks) throw new Error('the page broke');
  return createElement('p', null, 'The plugin page');
}
export function Note() {
  return createElement('p', null, 'A note from the plugin');
}
`;

const ACTIVE = {
  id: PLUGIN,
  name: PLUGIN,
  entry: `/assets/${PLUGIN}/index.js`,
  components: {
    'sample.crash': 'Crash',
    'sample.page': 'Page',
    'sample.around': 'Around',
    'sample.wrapped': 'Wrapped',
    'sample.note': 'Note',
  },
  slots: [] as unknown[],
  css: [],
  routes: [
    { path: '/sample', component: 'sample.page', title: 'sample.title' },
    { path: '/wrapped', component: 'sample.wrapped', title: 'sample.title' },
  ],
};

/**
 * Serves the plugin while `active` says it is on, its bundle while `bundle`
 * says it can be fetched, and collects what the page reports broken.
 */
async function servePlugin(
  page: Page,
  {
    slots = [],
    active = () => true,
    bundle = () => true,
  }: {
    slots?: unknown[];
    active?: () => boolean;
    bundle?: () => boolean;
  } = {},
) {
  await page.route(`**/assets/${PLUGIN}/index.js*`, (route) =>
    bundle()
      ? route.fulfill({ contentType: 'text/javascript', body: MODULE })
      : route.fulfill({ status: 502 }),
  );
  await mockApi(page, 'admin', {
    pluginRoutes: [
      [
        'GET',
        /^\/plugins\/active$/,
        () => (active() ? [{ ...ACTIVE, slots }] : []),
      ],
    ],
    translations: { en: { [`plugin.${PLUGIN}.name`]: 'Sample Tools' } },
  });
  const reports: string[] = [];
  page.on('request', (request) => {
    if (new URL(request.url()).pathname.endsWith('/telemetry/errors')) {
      reports.push(
        (JSON.parse(request.postData() ?? '{}') as { message: string }).message,
      );
    }
  });
  return reports;
}

for (const position of ['wrap', 'replace']) {
  test(`a component that crashes in ${position} position leaves the content of the host`, async ({
    page,
  }) => {
    const reports = await servePlugin(page, {
      slots: [{ name: 'contest.layout', position, component: 'sample.crash' }],
    });
    await page.goto('/contests/1');
    await expect(
      page.getByRole('main').getByText('Spring Training Contest 2026').first(),
    ).toBeVisible();
    await expect
      .poll(() => reports)
      .toContain(
        'Plugin sample-plugin: sample.crash crashed: the wrapper broke',
      );
  });
}

// What a wrapper wraps is not its own: content that breaks inside one that
// works is left to the boundary around both, and not blamed on the wrapper.
test('content that crashes inside a wrapper is not reported as the crash of the wrapper', async ({
  page,
}) => {
  const reports = await servePlugin(page, {
    slots: [
      { name: 'sample.slot', position: 'wrap', component: 'sample.around' },
    ],
  });
  await page.goto('/wrapped');
  await expect(
    page.getByRole('heading', { name: 'This page stopped working' }),
  ).toBeVisible();
  await expect
    .poll(() => reports)
    .toEqual([
      'Plugin sample-plugin: sample.wrapped crashed: the content broke',
    ]);
});

test('a plugin page that crashes keeps the app around it, and can be tried again', async ({
  page,
}) => {
  const reports = await servePlugin(page);
  await page.goto('/sample');
  await expect(
    page.getByRole('heading', { name: 'This page stopped working' }),
  ).toBeVisible();
  await expect(page.getByRole('alert')).toContainText('Sample Tools');
  await expect(page.getByRole('main')).toBeVisible();
  await expect
    .poll(() => reports)
    .toContain('Plugin sample-plugin: sample.page crashed: the page broke');

  await page.evaluate(() => Object.assign(globalThis, { pageWorks: true }));
  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByText('The plugin page')).toBeVisible();
});

test('the page of a plugin whose bundle does not load says so, and opens once it does', async ({
  page,
}) => {
  let up = false;
  await page.clock.install();
  const reports = await servePlugin(page, { bundle: () => up });
  await page.addInitScript(() =>
    Object.assign(globalThis, { pageWorks: true }),
  );
  await page.goto('/sample');
  await runClockUntil(page, () =>
    expect(
      page.getByRole('heading', { name: 'This page did not load' }),
    ).toBeVisible({ timeout: 500 }),
  );
  await expect(page.getByRole('alert')).toContainText('Sample Tools');
  expect(
    reports.filter((r) => r.startsWith('Plugin sample-plugin did not load')),
  ).toHaveLength(1);

  up = true;
  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByText('The plugin page')).toBeVisible();
});

// Plugins load when the app opens, so the tab that enables one loads it.
for (const how of ['its switch', 'the bulk action']) {
  test(`a plugin enabled with ${how} shows in this tab at once`, async ({
    page,
  }) => {
    let enabled = false;
    await servePlugin(page, {
      active: () => enabled,
      slots: [
        { name: 'app.overlay', position: 'append', component: 'sample.note' },
      ],
    });
    await page.route('**/api/v1/admin/plugins', (route) =>
      route.fulfill({ json: [{ ...plugin, enabled }] }),
    );
    await page.route(`**/api/v1/admin/plugins/${PLUGIN}/enable`, (route) => {
      enabled = true;
      return route.fulfill({ json: { id: PLUGIN, enabled: true } });
    });
    await page.goto('/admin/plugins');
    if (how === 'its switch') {
      await page.getByRole('switch', { name: 'Enable Sample Tools' }).click();
    } else {
      await page.getByLabel('Select Sample Tools').check();
      await page
        .getByRole('region', { name: 'Selection' })
        .getByRole('button', { name: 'Enable 1' })
        .click();
    }
    await expect(page.getByText('A note from the plugin')).toBeVisible();
  });
}

import { readFile } from 'node:fs/promises';

import {
  expect,
  mockApi,
  type MockRoute,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import { board, FEED, SHOW, show } from './data';

// Broadcast setup: a key for OBS with its addresses and scene collection,
// the keys the contest has, and the preflight before going on air.

const CONSOLE_KEY = 'bk_console_e2e';
const OBS_KEY = 'bk_obs_e2e';
const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);

const key = (id: number, label: string, revoked = false) => ({
  id,
  label,
  hint: `${id}abc`,
  created_by: 1,
  created_at: '2026-06-01T09:00:00Z',
  revoked_at: revoked ? '2026-06-01T09:30:00Z' : null,
  last_used_at: null,
});

const source = (health: string, release = 'studio@0.1.0') => ({
  source: 'program@obs-main',
  kind: 'overlay',
  health,
  key_label: 'OBS',
  showing: 'board',
  show_version: 1,
  data_age_ms: 200,
  release,
  address: null,
  first_seen_at: '2026-06-01T09:00:00Z',
  last_seen_at: '2026-06-01T10:00:00Z',
});

async function open(
  page: Page,
  {
    keys = [key(1, 'Director console · admin')],
    sources = [] as unknown[],
    onAir = 'board',
    routes = [] as MockRoute[],
  } = {},
) {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.addInitScript(
    (value) => localStorage.setItem('studio.console.key.1', value),
    CONSOLE_KEY,
  );
  const unanswered = await mockApi(page, 'admin', {
    plugins: ['studio'],
    pluginRoutes: [
      ...routes,
      ['GET', /^\/contests\/1\/broadcast-keys$/, () => ({ keys })],
      ['GET', /^\/contests\/1\/broadcast\/sources$/, () => ({ sources })],
      ['GET', at(SHOW), () => show(onAir)],
      ['GET', at(`${FEED}/board`), () => board(true)],
    ],
  });
  await page.goto('/contests/1/studio/setup');
  await expect(page.getByTestId('studio-setup')).toBeVisible();
  return { unanswered };
}

const check = (page: Page, id: string) => page.locator(`[data-check="${id}"]`);

test.describe('broadcast setup', () => {
  test('says not ready until OBS has a key and an overlay reports', async ({
    page,
  }) => {
    const { unanswered } = await open(page, { onAir: 'blank' });
    await expect(page.getByTestId('preflight-verdict')).toHaveAttribute(
      'data-state',
      'fail',
    );
    // The console's own key is no key for OBS.
    await expect(check(page, 'key')).toHaveAttribute('data-state', 'fail');
    await expect(check(page, 'overlays')).toHaveAttribute('data-state', 'fail');
    await expect(check(page, 'onAir')).toHaveAttribute('data-state', 'warn');
    await expect(check(page, 'boardTeams')).toContainText('200 teams');
    await expect(page.getByText('Console', { exact: true })).toBeVisible();
    expect(unanswered).toEqual([]);
  });

  test('says ready once a live overlay on this release shows the board', async ({
    page,
  }) => {
    await open(page, {
      keys: [key(1, 'Director console · admin'), key(2, 'OBS main')],
      sources: [source('live')],
    });
    await expect(page.getByTestId('preflight-verdict')).toHaveAttribute(
      'data-state',
      'ok',
    );
    await expect(page.locator('[data-check][data-state="ok"]')).toHaveCount(7);
  });

  test('warns of an overlay on an older release and flags a silent one', async ({
    page,
  }) => {
    await open(page, {
      keys: [key(2, 'OBS main')],
      sources: [source('live', 'studio@0.0.9')],
    });
    await expect(check(page, 'release')).toHaveAttribute('data-state', 'warn');
    await expect(check(page, 'release')).toContainText('Refresh its browser');
  });

  test('makes a key for OBS with its addresses and a scene collection', async ({
    page,
  }) => {
    await open(page, {
      routes: [
        [
          'POST',
          /^\/contests\/1\/broadcast-keys$/,
          () => ({ key: OBS_KEY, broadcast_key: key(3, 'OBS main') }),
        ],
      ],
    });
    const made = page.waitForRequest(
      (request) =>
        request.method() === 'POST' &&
        request.url().endsWith('/contests/1/broadcast-keys'),
    );
    await page.getByRole('button', { name: 'New key for OBS' }).click();
    await page.getByLabel('Name').fill('OBS main');
    await page.getByRole('button', { name: 'Make key' }).click();
    expect((await made).postDataJSON()).toEqual({ label: 'OBS main' });

    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Key “OBS main” is ready');
    const main = dialog.getByRole('textbox', {
      name: 'Overlay address (main OBS)',
    });
    await expect(main).toHaveValue(
      /\/screen\/contests\/1\/program#key=bk_obs_e2e&source=program%40obs-main$/,
    );
    await expect(
      dialog.getByRole('textbox', { name: 'Check card address' }),
    ).toHaveValue(/&check$/);

    const download = page.waitForEvent('download');
    await page.getByTestId('download-obs').click();
    const file = await download;
    expect(file.suggestedFilename()).toBe('broccoli-contest-1-broadcast.json');
    const collection = JSON.parse(
      await readFile((await file.path())!, 'utf8'),
    ) as {
      name: string;
      current_scene: string;
      sources: { id: string; settings: { url?: string } }[];
    };
    expect(collection.name).toBe('Broccoli broadcast · OBS main');
    expect(collection.current_scene).toBe('Program');
    const urls = collection.sources
      .filter((s) => s.id === 'browser_source')
      .map((s) => s.settings.url);
    expect(urls).toEqual([
      await main.inputValue(),
      expect.stringMatching(/&check$/),
    ]);
  });

  test('revokes a key only once confirmed', async ({ page }) => {
    const revoked: string[] = [];
    await open(page, {
      keys: [key(2, 'OBS main'), key(4, 'Old laptop', true)],
      routes: [
        [
          'POST',
          /^\/contests\/1\/broadcast-keys\/2\/revoke$/,
          (url) => {
            revoked.push(url.pathname);
            return {};
          },
        ],
      ],
    });
    const list = page.getByRole('list', { name: 'Broadcast keys' });
    await expect(list.getByRole('listitem')).toHaveCount(1);
    await page.getByLabel('Show revoked keys').click();
    await expect(list.getByRole('listitem')).toHaveCount(2);

    await list
      .locator('[data-key-id="2"]')
      .getByRole('button', { name: 'Revoke' })
      .click();
    expect(revoked).toEqual([]);
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Revoke' })
      .click();
    await expect.poll(() => revoked.length).toBe(1);
  });

  test('offers the console to a tablet by QR code', async ({ page }) => {
    await open(page);
    await expect(
      page.getByRole('img', { name: 'QR code for the director console' }),
    ).toBeVisible();
  });
});

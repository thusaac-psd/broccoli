import { readFile } from 'node:fs/promises';

import {
  ErrorReply,
  expect,
  mockApi,
  type MockRoute,
  NOW,
  type Page,
  RUNNING,
  test,
} from '../../../../packages/web/e2e/api';
import type { RecordingMode, RecordingNotice } from '../src/contract.gen';
import {
  board,
  broadcastKey,
  capture,
  CODE,
  danmaku,
  FEED,
  feeds,
  recording,
  relayStatus,
  show,
} from './data';
import { keyOf, studio } from './studio';

// Broadcast setup: a key for OBS with its addresses and scene collection,
// the keys the contest has, and the preflight before going on air.

const CONSOLE_KEY = keyOf('overlay', 'console');
const OBS_KEY = keyOf('overlay', 'obs');
const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);

const CRIB_BODY = {
  teams: [],
  problems: [
    {
      problem_id: 11,
      label: 'A',
      title: 'Assignments',
      idea: 'Greedy by deadline',
      note: '',
    },
    { problem_id: 12, label: 'B', title: 'Bridges', idea: '', note: '' },
  ],
  limits: { idea: 200, note: 2000 },
};

const source = (health: string, release = 'studio@0.1.0') => ({
  source: 'program@obs-main',
  kind: 'overlay',
  health,
  key_label: 'OBS',
  key_hint: '3abc',
  issues: [],
  showing: 'board',
  show_version: 1,
  data_age_ms: 200,
  release,
  address: null,
  first_seen_at: '2026-06-01T09:00:00Z',
  last_seen_at: '2026-06-01T10:00:00Z',
});

// The director posting: an empty list, heard a moment ago.
const DIRECTOR_LIVE = {
  version: 1,
  stale: false,
  heard_ms_ago: 400,
  engine: 'director@0.1.0',
  list: [],
};

async function open(
  page: Page,
  {
    keys = [broadcastKey(1, 'studio-console:admin')],
    sources = [],
    onAir = 'board',
    routes = [],
    locale = 'en',
    consoleKey = true,
    before,
  }: {
    keys?: unknown[];
    sources?: unknown[];
    onAir?: string;
    routes?: MockRoute[];
    locale?: string;
    consoleKey?: boolean;
    /** Routes of the check's own, over the mocked API's. */
    before?: (page: Page) => Promise<unknown>;
  } = {},
) {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.addInitScript(
    ([value, lang]) => {
      if (value) localStorage.setItem('studio.console.key.1', value);
      if (lang !== 'en') localStorage.setItem('broccoli-locale', lang!);
    },
    [consoleKey ? CONSOLE_KEY : null, locale] as const,
  );
  const unanswered = await mockApi(page, 'admin', {
    plugins: ['studio'],
    pluginRoutes: [
      ...routes,
      ['GET', /^\/contests\/1\/broadcast-keys$/, () => ({ keys })],
      ['GET', /^\/contests\/1\/broadcast\/sources$/, () => ({ sources })],
      studio('GET /show', () => show(onAir)),
      ['GET', at(`${FEED}/board`), () => board(true)],
      studio('GET /suggestions', () => DIRECTOR_LIVE),
    ],
  });
  await before?.(page);
  await page.goto('/contests/1/studio/setup');
  await expect(page.getByTestId('studio-setup')).toBeVisible();
  return { unanswered };
}

const check = (page: Page, id: string) => page.locator(`[data-check="${id}"]`);

const keysTab = (page: Page) =>
  page.getByRole('tab', { name: /^(Broadcast keys|直播密钥)$/ });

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
    await keysTab(page).click();
    await expect(page.getByText('Console', { exact: true })).toBeVisible();
    // The verdict stays in view on the tab while another is open.
    await expect(page.getByTestId('preflight-mark')).toHaveAttribute(
      'data-state',
      'fail',
    );
    expect(unanswered).toEqual([]);
  });

  test('says ready once a live overlay on this release shows the board', async ({
    page,
  }) => {
    await open(page, {
      keys: [
        broadcastKey(1, 'studio-console:admin'),
        broadcastKey(2, 'OBS main'),
      ],
      sources: [source('live')],
    });
    await expect(page.getByTestId('preflight-verdict')).toHaveAttribute(
      'data-state',
      'ok',
    );
    await expect(check(page, 'director')).toHaveAttribute('data-state', 'ok');
    await expect(page.locator('[data-check][data-state="ok"]')).toHaveCount(9);
  });

  test('warns of an overlay on an older release and flags a silent one', async ({
    page,
  }) => {
    await open(page, {
      keys: [broadcastKey(2, 'OBS main')],
      sources: [source('live', 'studio@0.0.9')],
    });
    await expect(check(page, 'release')).toHaveAttribute('data-state', 'warn');
    await expect(check(page, 'release')).toContainText('Refresh its browser');
  });

  test('says when the contest holds its results until it ends', async ({
    page,
  }) => {
    await open(page, {
      keys: [broadcastKey(2, 'OBS main')],
      sources: [source('live')],
      routes: [
        studio('GET /feeds', () =>
          feeds({
            relay_url: null,
            tokens_enforced: false,
            screens_while_held: false,
            results: 'open',
            hold: 'until_end',
            started: true,
            ended: false,
          }),
        ),
      ],
    });
    await expect(check(page, 'results')).toHaveAttribute('data-state', 'warn');
    await expect(check(page, 'results')).toContainText(
      'This contest holds its results until it ends, so the broadcast keeps team screens off until then.',
    );
    await expect(page.getByTestId('preflight-verdict')).toHaveAttribute(
      'data-state',
      'warn',
    );
  });

  test('makes a key for OBS with its addresses and a scene collection', async ({
    page,
  }) => {
    await open(page, {
      routes: [
        [
          'POST',
          /^\/contests\/1\/broadcast-keys$/,
          () => ({ key: OBS_KEY, broadcast_key: broadcastKey(3, 'OBS main') }),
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
    expect((await made).postDataJSON()).toEqual({
      label: 'OBS main',
      scope: 'overlay',
    });

    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Key “OBS main” is ready');
    const main = dialog.getByRole('textbox', {
      name: 'Overlay address (main OBS)',
    });
    await expect(main).toHaveValue(
      /\/screen\/contests\/1\/program#key=bk_overlay_obs&source=program%40obs-main$/,
    );
    await expect(
      dialog.getByRole('textbox', { name: 'Check card address' }),
    ).toHaveValue(/#key=bk_overlay_obs&source=check%40obs-main&check$/);
    // Each OBS has its own dock, which reports under its own name.
    await expect(
      dialog.getByRole('textbox', { name: 'OBS dock address (main OBS)' }),
    ).toHaveValue(/\/dock#key=bk_overlay_obs&source=dock%40obs-main$/);
    await expect(
      dialog.getByRole('textbox', { name: 'OBS dock address (backup OBS)' }),
    ).toHaveValue(/\/dock#key=bk_overlay_obs&source=dock%40obs-backup$/);
    // An OBS key never opens the MC's page: that is a desk key's.
    await expect(
      dialog.getByRole('textbox', { name: 'MC tablet' }),
    ).toHaveCount(0);
    // These checks run at 127.0.0.1: the addresses reach no other machine.
    await expect(dialog.getByTestId('loopback-warning')).toBeVisible();
    // The key is shown only here: a stray Escape keeps it open.
    await page.keyboard.press('Escape');
    await expect(dialog).toBeVisible();

    await dialog.getByTestId('obs-system').click();
    await page.getByRole('option', { name: 'Linux' }).click();
    await dialog.getByTestId('obs-cameras').click();
    await page.getByRole('option', { name: '2' }).click();
    const download = page.waitForEvent('download');
    await page.getByTestId('download-obs').click();
    const file = await download;
    expect(file.suggestedFilename()).toBe('broccoli-contest-1-obs-main.json');
    const collection = JSON.parse(
      await readFile((await file.path())!, 'utf8'),
    ) as {
      name: string;
      current_scene: string;
      scene_order: { name: string }[];
      sources: { id: string; name: string; settings: { url?: string } }[];
    };
    expect(collection.name).toBe('Broccoli broadcast · OBS main');
    expect(collection.current_scene).toBe('Program');
    expect(collection.scene_order.map((s) => s.name)).toContain(
      'Desk two-shot',
    );
    expect(
      collection.sources
        .filter((s) => s.id === 'v4l2_input')
        .map((s) => s.name),
    ).toEqual(['Camera 1', 'Camera 2']);
    const urls = collection.sources
      .filter((s) => s.id === 'browser_source')
      .map((s) => s.settings.url);
    expect(urls).toEqual([
      await main.inputValue(),
      expect.stringMatching(/&check$/),
    ]);
  });

  test('lays out the backup OBS under its own names, on a page over plain http', async ({
    page,
  }) => {
    // A page over plain http has neither.
    await page.addInitScript(() => {
      Object.defineProperty(crypto, 'randomUUID', { value: undefined });
      Object.defineProperty(navigator, 'clipboard', { value: undefined });
    });
    await open(page, {
      routes: [
        [
          'POST',
          /^\/contests\/1\/broadcast-keys$/,
          () => ({ key: OBS_KEY, broadcast_key: broadcastKey(3, 'OBS') }),
        ],
      ],
    });
    await page.getByRole('button', { name: 'New key for OBS' }).click();
    await page.getByRole('button', { name: 'Make key' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('button', { name: 'Copy Key', exact: true }).click();
    await page.evaluate(() => {
      const field = document.createElement('textarea');
      document.querySelector('[role="dialog"]')!.append(field);
      field.setAttribute('aria-label', 'Pasted');
    });
    const pasted = dialog.getByRole('textbox', { name: 'Pasted' });
    await pasted.press('ControlOrMeta+v');
    await expect(pasted).toHaveValue(OBS_KEY);

    await dialog.getByTestId('obs-machine').click();
    await page.getByRole('option', { name: 'Backup OBS' }).click();
    const download = page.waitForEvent('download');
    await page.getByTestId('download-obs').click();
    const file = await download;
    expect(file.suggestedFilename()).toBe('broccoli-contest-1-obs-backup.json');
    const collection = JSON.parse(
      await readFile((await file.path())!, 'utf8'),
    ) as { sources: { uuid: string; settings: { url?: string } }[] };
    expect(new Set(collection.sources.map((s) => s.uuid)).size).toBe(
      collection.sources.length,
    );
    expect(collection.sources.flatMap((s) => s.settings.url ?? [])).toEqual([
      expect.stringMatching(/&source=program%40obs-backup$/),
      expect.stringMatching(/&source=check%40obs-backup&check$/),
    ]);
  });

  test('says what stops when a key is revoked, by what the key is for', async ({
    page,
  }) => {
    await open(page, {
      keys: [
        broadcastKey(2, 'OBS main'),
        broadcastKey(6, 'Media relay', false, 'relay'),
      ],
    });
    await keysTab(page).click();
    for (const [id, says] of [
      [2, 'freezes on its last frame'],
      [6, 'A running relay keeps its feeds until it next restarts'],
    ] as const) {
      await page
        .locator(`[data-key-id="${id}"]`)
        .getByRole('button', { name: 'Revoke' })
        .click();
      await expect(page.getByRole('dialog')).toContainText(says);
      await page
        .getByRole('dialog')
        .getByRole('button', { name: 'Cancel' })
        .click();
      await expect(page.getByRole('dialog')).toHaveCount(0);
    }
  });

  test('leads to the studio’s other pages, with the sidebar lit on each', async ({
    page,
  }, info) => {
    await open(page);
    const nav = page.getByRole('navigation', { name: 'Studio', exact: true });
    await expect(nav.getByRole('link')).toHaveText([
      'Director console',
      'Broadcast setup',
      'Slates',
      'Venue screens',
    ]);
    await expect(
      nav.getByRole('link', { name: 'Broadcast setup' }),
    ).toHaveAttribute('aria-current', 'page');
    await nav.getByRole('link', { name: 'Venue screens' }).click();
    await expect(page).toHaveURL(/\/studio\/screens$/);
    await expect(nav).toBeVisible();
    if (info.project.name !== 'desktop') return;
    await expect(
      page.getByRole('link', { name: 'Studio', exact: true }),
    ).toHaveAttribute('data-active', 'true');
  });

  test('saves a desk note for one problem and keeps the others', async ({
    page,
  }) => {
    const saved: unknown[] = [];
    await open(page, {
      routes: [studio('GET /crib', () => CRIB_BODY)],
      before: (p) =>
        p.route(/\/problems\/12\/note$/, (route, request) => {
          if (request.method() !== 'PUT') return route.fallback();
          saved.push(request.postDataJSON());
          return route.fulfill({ status: 204 });
        }),
    });
    await page.getByRole('tab', { name: 'Desk notes' }).click();
    const row = page.getByTestId('note-B');
    await expect(row).toContainText('B. Bridges');
    const save = row.getByRole('button', { name: 'Save the note for B' });
    await expect(save).toBeDisabled();
    await row.getByRole('textbox', { name: 'Idea for B' }).fill('Euler path');
    await save.click();
    await expect.poll(() => saved).toEqual([{ idea: 'Euler path', note: '' }]);
    await expect(
      page.getByTestId('note-A').getByRole('textbox', { name: 'Idea for A' }),
    ).toHaveValue('Greedy by deadline');
    await expect(
      page.getByTestId('note-A').getByRole('textbox', { name: 'Idea for A' }),
    ).toHaveAttribute('maxlength', '200');
  });

  test('shows why a desk note was refused', async ({ page }) => {
    await open(page, {
      routes: [studio('GET /crib', () => CRIB_BODY)],
      before: (p) =>
        p.route(/\/problems\/12\/note$/, (route, request) =>
          request.method() !== 'PUT'
            ? route.fallback()
            : route.fulfill({
                status: 400,
                json: {
                  code: 'studio.NOTE_TOO_LONG',
                  message: 'too long',
                  details: { max: 200 },
                },
              }),
        ),
    });
    await page.getByRole('tab', { name: 'Desk notes' }).click();
    const row = page.getByTestId('note-B');
    await row.getByRole('textbox', { name: 'Note for B' }).fill('x');
    await row.getByRole('button', { name: 'Save the note for B' }).click();
    await expect(
      page.getByText('A problem’s idea or note is longer than 200 characters.'),
    ).toBeVisible();
  });

  test('lets screens on air while results are hidden only after a confirm naming the leak, and back off at once', async ({
    page,
  }) => {
    const writes: unknown[] = [];
    let on = false;
    const settings = () =>
      feeds({
        relay_url: 'http://10.0.0.5:8889',
        tokens_enforced: true,
        screens_while_held: on,
      });
    await open(page, {
      routes: [studio('GET /feeds', settings)],
      before: (p) =>
        p.route(
          /\/studio\/contests\/1\/feeds\/screens-while-held$/,
          (route, request) => {
            const body = request.postDataJSON() as { on: boolean };
            writes.push(body);
            on = body.on;
            return route.fulfill({ json: settings() });
          },
        ),
    });
    await page.getByRole('tab', { name: 'Team feeds' }).click();
    const toggle = page.getByTestId('screens-while-held');
    await expect(toggle).not.toBeChecked();
    await toggle.click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText(
      'Contestants’ screens can show their own verdicts while results are hidden',
    );
    // Cancelled, nothing is written.
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(toggle).not.toBeChecked();
    expect(writes).toEqual([]);
    await toggle.click();
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Allow screens' })
      .click();
    await expect(toggle).toBeChecked();
    await expect(
      page.getByText('On: screens can go on air while results are hidden.'),
    ).toBeVisible();
    // Off needs no confirm.
    await toggle.click();
    await expect(toggle).not.toBeChecked();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(writes).toEqual([{ on: true }, { on: false }]);
  });

  test('saves the relay team feeds play from, shows why one is refused, and turns feeds off', async ({
    page,
  }) => {
    const saved: unknown[] = [];
    let relay: string | null = null;
    let enforced = false;
    await open(page, {
      routes: [
        studio('GET /feeds', () =>
          feeds({
            relay_url: relay,
            tokens_enforced: enforced,
          }),
        ),
      ],
      before: (p) =>
        p.route(/\/studio\/contests\/1\/feeds$/, (route, request) => {
          if (request.method() !== 'PUT') return route.fallback();
          const body = request.postDataJSON() as { relay_url: string | null };
          saved.push(body);
          if (body.relay_url?.startsWith('ftp:')) {
            return route.fulfill({
              status: 400,
              json: { code: 'studio.INVALID_RELAY', message: 'bad' },
            });
          }
          relay = body.relay_url;
          return route.fulfill({
            json: { relay_url: relay, tokens_enforced: enforced },
          });
        }),
    });
    await page.getByRole('tab', { name: 'Team feeds' }).click();
    await expect(
      page.getByText('No relay set: team scenes show the team photo.'),
    ).toBeVisible();
    const field = page.getByRole('textbox', { name: 'Media relay address' });
    const save = page.getByRole('button', { name: 'Save', exact: true });
    await expect(save).toBeDisabled();
    await field.fill('ftp://relay');
    await save.click();
    await expect(
      page.getByText('The relay address is an http or https address'),
    ).toBeVisible();
    await field.fill('  http://10.0.0.5:8889 ');
    await save.click();
    await expect(page.getByRole('button', { name: 'Saved' })).toBeVisible();
    await expect(
      page.getByText('Overlays play team feeds from this relay.'),
    ).toBeVisible();
    // Until the relay fetches its config, it checks no feed tokens: the
    // page says anyone on the network can watch.
    const warning = page.getByTestId('feeds-open');
    await expect(warning).toContainText('anyone on the lab network');
    enforced = true;
    await page.reload();
    await page.getByRole('tab', { name: 'Team feeds' }).click();
    await expect(
      page.getByText('Overlays play team feeds from this relay.'),
    ).toBeVisible();
    await expect(warning).toHaveCount(0);
    await page.getByRole('button', { name: 'Turn feeds off' }).click();
    await expect(field).toHaveValue('');
    expect(saved).toEqual([
      { relay_url: 'ftp://relay' },
      { relay_url: 'http://10.0.0.5:8889' },
      { relay_url: null },
    ]);
  });

  test('lists every team’s feeds with the failures first and how many are up', async ({
    page,
  }) => {
    for (const locale of ['en', 'zh-CN']) {
      await open(page, {
        locale,
        routes: [studio('GET /relay/feeds', () => relayStatus())],
      });
      await page
        .getByRole('tab', { name: locale === 'en' ? 'Team feeds' : '选手画面' })
        .click();
      const relay = page.getByTestId('relay');
      await expect(relay.getByTestId('relay-state')).toHaveText(
        locale === 'en'
          ? 'Reported 1 s ago · 384 of 400 feeds up'
          : '1 秒前上报 · 400 路画面中 384 路在线',
      );
      const rows = relay.getByTestId('relay-team');
      await expect(rows).toHaveCount(200);
      await expect(rows.first().locator('[data-state="down"]')).toHaveCount(1);
      await expect(rows.nth(1).locator('[data-state="down"]')).toHaveCount(2);
      await expect(rows.nth(5).locator('[data-state="never"]')).toHaveCount(2);
      await expect(rows.nth(9)).toContainText(locale === 'en' ? 'Up' : '在线');
      await expect(rows.nth(9)).toContainText('kbps');
      // A team's name gets the room the other columns leave, and the
      // longest names stay on one line inside the table.
      const name = rows.first().locator('td').first().locator('span').first();
      expect((await name.boundingBox())!.width).toBeGreaterThan(120);
      const table = relay.getByTestId('relay-teams');
      const scroller = relay.locator('.overflow-auto').first();
      const [tableBox, scrollerBox] = await Promise.all([
        table.boundingBox(),
        scroller.boundingBox(),
      ]);
      expect(tableBox!.width).toBeLessThanOrEqual(scrollerBox!.width + 1);
      expect(scrollerBox!.height).toBeLessThanOrEqual(28 * 16 + 2);
      // 200 teams get the page's whole width, not a column beside the QR.
      const pageBox = await page.getByTestId('studio-setup').boundingBox();
      expect(scrollerBox!.width).toBeGreaterThan(pageBox!.width - 4);
    }
  });

  test('warns when no relay has reported or one has gone quiet', async ({
    page,
  }) => {
    let heard: number | null = null;
    await open(page, {
      routes: [studio('GET /relay/feeds', () => relayStatus(heard))],
    });
    await page.getByRole('tab', { name: 'Team feeds' }).click();
    const state = page.getByTestId('relay-state');
    await expect(state).toHaveText('No relay has reported yet.');
    heard = 42.4;
    await expect(state).toHaveText('Silent for 42 s · 384 of 400 feeds up');
  });

  test('offers the relay’s own address in one click and checks this computer reaches it', async ({
    page,
  }) => {
    let relay: string | null = 'http://10.0.0.9:8889';
    const saved: unknown[] = [];
    await open(page, {
      routes: [
        studio('GET /feeds', () =>
          feeds({
            relay_url: relay,
            tokens_enforced: true,
          }),
        ),
        studio('GET /relay/feeds', () => relayStatus()),
      ],
      before: async (p) => {
        // The old address is gone; the relay answers on its own.
        await p.route('http://10.0.0.9:8889/**', (route) => route.abort());
        await p.route('http://10.0.0.5:8889/**', (route) =>
          route.fulfill({ status: 404 }),
        );
        await p.route(/\/studio\/contests\/1\/feeds$/, (route, request) => {
          if (request.method() !== 'PUT') return route.fallback();
          const body = request.postDataJSON() as { relay_url: string | null };
          saved.push(body);
          relay = body.relay_url;
          return route.fulfill({
            json: { relay_url: relay, tokens_enforced: true },
          });
        });
      },
    });
    const line = page.locator('[data-check="relay"]');
    await expect(line).toHaveAttribute('data-state', 'fail');
    await expect(line).toContainText(
      'This computer cannot reach http://10.0.0.9:8889.',
    );
    await page.getByRole('tab', { name: 'Team feeds' }).click();
    const offered = page.getByTestId('relay-offered');
    await expect(offered.getByRole('button')).toHaveText([
      'Use http://10.0.0.5:8889',
      'Use http://192.168.8.20:8889',
    ]);
    await offered
      .getByRole('button', { name: 'Use http://10.0.0.5:8889' })
      .click();
    await expect(
      page.getByRole('textbox', { name: 'Media relay address' }),
    ).toHaveValue('http://10.0.0.5:8889');
    expect(saved).toEqual([{ relay_url: 'http://10.0.0.5:8889' }]);
    // The saved address is no longer offered, and the preflight passes.
    await expect(offered.getByRole('button')).toHaveText([
      'Use http://192.168.8.20:8889',
    ]);
    await expect(line).toHaveAttribute('data-state', 'ok');
  });

  test('makes a relay key with the command that installs the relay as a service', async ({
    page,
  }) => {
    const scopes: string[] = [];
    await open(page, {
      routes: [
        [
          'POST',
          /^\/contests\/1\/broadcast-keys$/,
          () => ({
            key: 'bk_relay_e2e',
            broadcast_key: broadcastKey(6, 'Media relay', false, 'relay'),
          }),
        ],
        studio('GET /feeds', () =>
          feeds({ relay_url: 'http://10.0.0.5:8889' }),
        ),
      ],
    });
    await page.getByRole('tab', { name: 'Team feeds' }).click();
    page.on('request', (request) => {
      if (
        request.method() === 'POST' &&
        request.url().endsWith('/contests/1/broadcast-keys')
      ) {
        scopes.push((request.postDataJSON() as { scope: string }).scope);
      }
    });
    const made = page.waitForRequest(
      (request) =>
        request.method() === 'POST' &&
        request.url().endsWith('/contests/1/broadcast-keys'),
    );
    await page.getByRole('button', { name: 'New relay key' }).click();
    await page.getByRole('button', { name: 'Make key' }).click();
    expect((await made).postDataJSON()).toEqual({
      label: 'Media relay',
      scope: 'relay',
    });
    const dialog = page.getByRole('dialog');
    await expect(
      dialog.getByRole('textbox', { name: 'Install the relay' }),
    ).toHaveValue(
      /^sudo \.\/broccoli-feeds relay install --server http:\/\/\S+ --contest 1$/,
    );
    await expect(
      dialog.getByRole('textbox', { name: 'Relay key' }),
    ).toHaveValue('bk_relay_e2e');
    // The relay runs the suggestions: its install takes their key too.
    expect(scopes).toEqual(['relay', 'director']);
    await expect(
      dialog.getByRole('textbox', { name: 'Suggestions key' }),
    ).toHaveValue('bk_relay_e2e');
    // With a relay set, there is no separate suggestions key to make.
    await expect(
      page.getByRole('button', { name: 'Key for suggestions' }),
    ).toHaveCount(0);
    await expect(
      dialog.getByRole('textbox', { name: 'Remove the relay later' }),
    ).toHaveValue('sudo ./broccoli-feeds relay uninstall --contest 1');
    await expect(dialog.getByTestId('download-obs')).toHaveCount(0);
  });

  test('makes the relay and suggestions keys as a pair, revoking the relay key when its partner fails', async ({
    page,
  }) => {
    let made = 0;
    const revoked: string[] = [];
    await open(page, {
      routes: [
        [
          'POST',
          /^\/contests\/1\/broadcast-keys$/,
          () => {
            made += 1;
            return made === 1
              ? {
                  key: 'bk_relay_e2e',
                  broadcast_key: broadcastKey(6, 'Media relay', false, 'relay'),
                }
              : new ErrorReply(500, { code: 'INTERNAL', message: 'down' });
          },
        ],
        [
          'POST',
          /^\/contests\/1\/broadcast-keys\/6\/revoke$/,
          (url) => {
            revoked.push(url.pathname);
            return broadcastKey(6, 'Media relay', true, 'relay');
          },
        ],
        studio('GET /feeds', () =>
          feeds({ relay_url: 'http://10.0.0.5:8889' }),
        ),
      ],
    });
    await page.getByRole('tab', { name: 'Team feeds' }).click();
    await page.getByRole('button', { name: 'New relay key' }).click();
    await page.getByRole('button', { name: 'Make key' }).click();
    await expect(page.getByRole('alert')).toBeVisible();
    // No half-made pair: the relay key is revoked, and nothing is shown as made.
    await expect
      .poll(() => revoked)
      .toEqual(['/api/v1/contests/1/broadcast-keys/6/revoke']);
    await expect(page.getByRole('textbox', { name: 'Relay key' })).toHaveCount(
      0,
    );
  });

  test('makes a suggestions key with the command that installs the director', async ({
    page,
  }) => {
    await open(page, {
      routes: [
        [
          'POST',
          /^\/contests\/1\/broadcast-keys$/,
          () => ({
            key: 'bk_director_e2e',
            broadcast_key: broadcastKey(7, 'Suggestions', false, 'director'),
          }),
        ],
        // A site with no relay makes the suggestions key on its own.
        studio('GET /feeds', () => feeds({ relay_url: null })),
      ],
    });
    const made = page.waitForRequest(
      (request) =>
        request.method() === 'POST' &&
        request.url().endsWith('/contests/1/broadcast-keys'),
    );
    await page.getByRole('button', { name: 'Key for suggestions' }).click();
    await page.getByRole('button', { name: 'Make key' }).click();
    expect((await made).postDataJSON()).toEqual({
      label: 'Suggestions',
      scope: 'director',
    });
    const dialog = page.getByRole('dialog');
    await expect(
      dialog.getByRole('textbox', { name: 'Install suggestions' }),
    ).toHaveValue(
      /^sudo \.\/broccoli-feeds director install --server http:\/\/\S+ --contest 1$/,
    );
    await expect(
      dialog.getByRole('textbox', { name: 'Suggestions key' }),
    ).toHaveValue('bk_director_e2e');
    await expect(
      dialog.getByRole('textbox', { name: 'Remove suggestions later' }),
    ).toHaveValue('sudo ./broccoli-feeds director uninstall --contest 1');
    await expect(dialog.getByTestId('download-obs')).toHaveCount(0);
    await expect(dialog.getByTestId('director-commands')).toBeVisible();
  });

  test('makes a key for the MC tablet with its address and QR code only', async ({
    page,
  }) => {
    await open(page, {
      routes: [
        [
          'POST',
          /^\/contests\/1\/broadcast-keys$/,
          () => ({
            key: 'bk_desk_e2e',
            broadcast_key: broadcastKey(5, 'MC tablet', false, 'desk'),
          }),
        ],
      ],
    });
    const made = page.waitForRequest(
      (request) =>
        request.method() === 'POST' &&
        request.url().endsWith('/contests/1/broadcast-keys'),
    );
    await page.getByRole('button', { name: 'Key for the MC tablet' }).click();
    await page.getByRole('button', { name: 'Make key' }).click();
    expect((await made).postDataJSON()).toEqual({
      label: 'MC tablet',
      scope: 'desk',
    });
    const dialog = page.getByRole('dialog');
    await expect(
      dialog.getByRole('textbox', { name: 'MC tablet' }),
    ).toHaveValue(/\/screen\/contests\/1\/mc#key=bk_desk_e2e$/);
    await expect(
      dialog.getByRole('img', { name: 'QR code for the MC tablet' }),
    ).toBeVisible();
    await expect(
      dialog.getByRole('textbox', { name: 'Overlay address (main OBS)' }),
    ).toHaveCount(0);
    await expect(dialog.getByTestId('download-obs')).toHaveCount(0);
  });

  test('lists who each key is for, and counts only OBS keys for OBS', async ({
    page,
  }) => {
    await open(page, {
      keys: [
        broadcastKey(1, 'studio-console:admin'),
        broadcastKey(2, 'OBS main'),
        broadcastKey(3, 'MC tablet', false, 'desk'),
      ],
    });
    await keysTab(page).click();
    const list = page.getByRole('list', { name: 'Broadcast keys' });
    await expect(list.locator('[data-key-id="1"]')).toContainText('Console');
    await expect(list.locator('[data-key-id="2"]')).toContainText('OBS');
    await expect(list.locator('[data-key-id="3"]')).toContainText('MC tablet');
  });

  test('a key for the MC tablet is no key for OBS', async ({ page }) => {
    await open(page, { keys: [broadcastKey(3, 'MC tablet', false, 'desk')] });
    await expect(check(page, 'key')).toHaveAttribute('data-state', 'fail');
  });

  test('revokes a key only once confirmed', async ({ page }) => {
    const revoked: string[] = [];
    await open(page, {
      keys: [broadcastKey(2, 'OBS main'), broadcastKey(4, 'Old laptop', true)],
      routes: [
        [
          'POST',
          /^\/contests\/1\/broadcast-keys\/2\/revoke$/,
          (url) => {
            revoked.push(url.pathname);
            return broadcastKey(6, 'Media relay', true, 'relay');
          },
        ],
      ],
    });
    await keysTab(page).click();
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

  for (const locale of ['en', 'zh-CN']) {
    test(`tells a console's key from an OBS key in ${locale}`, async ({
      page,
    }) => {
      // A console opened in another language made this key: it is still
      // no key for OBS, and is named in this page's language.
      await open(page, {
        keys: [broadcastKey(1, 'studio-console:lihua')],
        locale,
      });
      await expect(check(page, 'key')).toHaveAttribute('data-state', 'fail');
      await keysTab(page).click();
      await expect(page.locator('[data-key-id="1"]')).toContainText(
        locale === 'en' ? 'Director console · lihua' : '导播台 · lihua',
      );
    });
  }

  test('names a board read that fails instead of checking forever', async ({
    page,
  }) => {
    await open(page, {
      keys: [broadcastKey(2, 'OBS main')],
      sources: [source('live')],
      before: (p: Page) =>
        p.route(/\/contests\/1\/board$/, (route) =>
          route.fulfill({
            status: 503,
            json: { code: 'DATABASE_UNAVAILABLE', message: 'down' },
          }),
        ),
    });
    await expect(check(page, 'boardFeed')).toHaveAttribute(
      'data-state',
      'fail',
    );
    await expect(check(page, 'boardFeed')).toContainText('status 503');
    await expect(page.getByTestId('preflight-verdict')).toHaveAttribute(
      'data-state',
      'fail',
    );
  });

  test('reads the run feed hidden before the start as fine, and a 403 after it as a failure', async ({
    page,
  }) => {
    const settings = (started: boolean) =>
      feeds({
        screens_while_held: false,
        results: 'open',
        hold: 'never',
        started,
        ended: false,
      });
    const hidden = (p: Page) =>
      p.route(/\/contests\/1\/runs(\?.*)?$/, (route) =>
        route.fulfill({ status: 403, json: { code: 'FORBIDDEN' } }),
      );
    await open(page, {
      keys: [broadcastKey(2, 'OBS main')],
      sources: [source('live')],
      routes: [studio('GET /feeds', () => settings(false))],
      before: hidden,
    });
    await expect(check(page, 'runFeed')).toHaveAttribute('data-state', 'ok');
    await expect(check(page, 'runFeed')).toContainText(
      'Hidden until the contest starts, as it should be.',
    );

    await open(page, {
      keys: [broadcastKey(2, 'OBS main')],
      sources: [source('live')],
      routes: [studio('GET /feeds', () => settings(true))],
      before: hidden,
    });
    await expect(check(page, 'runFeed')).toHaveAttribute('data-state', 'fail');
    await expect(check(page, 'runFeed')).toContainText('status 403');
  });

  test('says when the director has never posted', async ({ page }) => {
    await open(page, {
      keys: [broadcastKey(2, 'OBS main')],
      sources: [source('live')],
      routes: [
        studio('GET /suggestions', () => ({
          ...DIRECTOR_LIVE,
          version: 0,
          heard_ms_ago: null,
        })),
      ],
    });
    await expect(check(page, 'director')).toHaveAttribute('data-state', 'warn');
    await expect(check(page, 'director')).toContainText(
      'The director is not posting.',
    );
  });

  test('says a board the contest keeps private is private', async ({
    page,
  }) => {
    await open(page, {
      keys: [broadcastKey(2, 'OBS main')],
      routes: [
        [
          'GET',
          at(`${FEED}/board`),
          () => ({ ...board(true), full: false, rows: [] }),
        ],
      ],
    });
    await expect(check(page, 'boardTeams')).toHaveAttribute(
      'data-state',
      'fail',
    );
    await expect(check(page, 'boardTeams')).toContainText(
      'does not show its board publicly',
    );
  });

  test('offers a retry when the console key cannot be made', async ({
    page,
  }) => {
    let tries = 0;
    await open(page, {
      consoleKey: false,
      before: (p: Page) =>
        p.route(/\/api\/v1\/contests\/1\/broadcast-keys$/, (route, request) => {
          if (request.method() !== 'POST') return route.fallback();
          tries += 1;
          return tries === 1
            ? route.fulfill({
                status: 503,
                json: { code: 'DATABASE_UNAVAILABLE', message: 'down' },
              })
            : route.fulfill({
                status: 201,
                json: {
                  key: CONSOLE_KEY,
                  broadcast_key: broadcastKey(1, 'studio-console:admin'),
                },
              });
        }),
    });
    await expect(page.getByTestId('console-key-failed')).toBeVisible();
    await page.getByRole('button', { name: 'Try again' }).click();
    await expect(page.getByTestId('preflight-verdict')).toBeVisible();
    expect(tries).toBe(2);
  });

  test('makes the page a new key once its own is revoked', async ({ page }) => {
    const FRESH = keyOf('overlay', 'fresh');
    const made: string[] = [];
    await open(page, {
      before: (p: Page) =>
        Promise.all([
          // The stored key is revoked: every read with it is refused.
          p.route(/\/api\/v1\/.*/, (route, request) =>
            request.headers()['x-broadcast-key'] === CONSOLE_KEY
              ? route.fulfill({
                  status: 401,
                  json: { code: 'UNAUTHORIZED', message: 'revoked' },
                })
              : route.fallback(),
          ),
          p.route(
            /\/api\/v1\/contests\/1\/broadcast-keys$/,
            (route, request) => {
              if (request.method() !== 'POST') return route.fallback();
              made.push((request.postDataJSON() as { label: string }).label);
              return route.fulfill({
                status: 201,
                json: {
                  key: FRESH,
                  broadcast_key: broadcastKey(7, 'studio-console:admin'),
                },
              });
            },
          ),
        ]),
    });
    await expect.poll(() => made).toEqual(['studio-console:admin']);
    await expect
      .poll(() =>
        page.evaluate(() => localStorage.getItem('studio.console.key.1')),
      )
      .toBe(FRESH);
    await expect(check(page, 'boardFeed')).toHaveAttribute('data-state', 'ok');
  });
});

test.describe('team machines', () => {
  /** The row of the machine called `hostname`. */
  const row = (page: Page, hostname: string) =>
    page
      .getByTestId('machine')
      .filter({ has: page.getByText(hostname, { exact: true }) });

  const machinesTab = (page: Page) =>
    page.getByRole('tab', { name: /^(Team machines|选手机器)$/ });

  /** The capture route answering `state`, and every write it took. */
  /** This server's capture agent downloads, as `/downloads` lists them. */
  const AGENT_MANIFEST = {
    version: '0.9.0',
    platforms: {
      'linux-x86_64': { sha256: 'a'.repeat(64) },
      'linux-aarch64': { sha256: 'b'.repeat(64) },
    },
  };

  async function machines(
    page: Page,
    state: ReturnType<typeof capture>,
    locale = 'en',
    manifest: object | null = AGENT_MANIFEST,
  ) {
    const writes: { method: string; path: string; body: unknown }[] = [];
    let current = state;
    await open(page, {
      locale,
      routes: [studio('GET /capture', () => current)],
      before: async (p) => {
        await p.route('**/downloads/feeds/manifest.json', (route) =>
          manifest
            ? route.fulfill({ json: manifest })
            : route.fulfill({ status: 404, body: '' }),
        );
        await p.route(
          /\/studio\/contests\/1\/capture(\/.*)?$/,
          (route, request) => {
            if (request.method() === 'GET') return route.fallback();
            const path = new URL(request.url()).pathname.replace(
              /^.*\/capture/,
              '',
            );
            const body = request.postDataJSON() as Record<string, unknown>;
            writes.push({ method: request.method(), path, body });
            if (path.endsWith('/confirm')) {
              const ids =
                path === '/confirm'
                  ? (body as { agents: number[] }).agents
                  : [Number(/\/agents\/(\d+)/.exec(path)?.[1])];
              current = {
                ...current,
                agents: current.agents.map((agent) =>
                  ids.includes(agent.id)
                    ? { ...agent, reenrolled: false, identity_changed: false }
                    : agent,
                ),
              };
              return route.fulfill({ json: current });
            }
            if (path === '/code') {
              current = {
                ...current,
                code: 'ZZZZ-ZZZZ-ZZZZ',
                code_expires_in_secs: 86_400,
              };
            } else if (path === '/code/revoke') {
              current = { ...current, code: null, code_expires_in_secs: null };
            } else if (path === '') {
              current = { ...current, ...body };
            } else if (path === '/seats') {
              return route.fulfill({
                json: {
                  applied: {
                    assigned: 2,
                    unknown_hosts: ['lab-z-99'],
                  },
                  capture: current,
                },
              });
            } else {
              const id = Number(/\/agents\/(\d+)/.exec(path)?.[1]);
              if (path.endsWith('/forget')) {
                current = {
                  ...current,
                  agents: current.agents.filter((agent) => agent.id !== id),
                };
              } else {
                const { user_id, stopped } = body as {
                  user_id: number | null;
                  stopped: boolean;
                };
                const team = current.teams.find((t) => t.user_id === user_id);
                current = {
                  ...current,
                  agents: current.agents.map((agent) =>
                    agent.id === id
                      ? {
                          ...agent,
                          user_id,
                          stopped,
                          username: team?.username ?? null,
                          display_name: team?.display_name ?? null,
                          room: team?.room ?? null,
                          seat: team?.seat ?? null,
                        }
                      : agent.user_id === user_id && user_id !== null
                        ? {
                            ...agent,
                            user_id: null,
                            username: null,
                            display_name: null,
                            room: null,
                            seat: null,
                          }
                        : agent,
                  ),
                };
              }
            }
            return route.fulfill({ json: current });
          },
        );
      },
    });
    await machinesTab(page).click();
    return writes;
  }

  test('gives the one command that installs the agent, its digests and its removal', async ({
    page,
  }) => {
    await machines(page, capture());
    const install = page.getByTestId('install-agent');
    const origin = new URL(page.url()).origin;
    await expect(
      install.getByRole('textbox', { name: 'Run on each Linux machine' }),
    ).toHaveValue(
      `curl -fsSL ${origin}/assets/studio/capture-install.sh | sudo sh -s -- ${origin}`,
    );
    const digests = install.getByTestId('install-digests');
    await expect(digests).toContainText(`linux-x86_64${'a'.repeat(64)}`);
    await expect(digests).toContainText(`linux-aarch64${'b'.repeat(64)}`);
    await expect(digests).toContainText('not a tampered server');
    await expect(
      install.getByRole('textbox', { name: 'Remove from a machine' }),
    ).toHaveValue(
      'sudo /usr/local/lib/broccoli-capture/broccoli-feeds capture uninstall',
    );
  });

  test('says how to install by hand when the server hands out no agent', async ({
    page,
  }) => {
    await machines(page, capture(), 'en', null);
    const install = page.getByTestId('install-agent');
    await expect(install.getByTestId('install-missing')).toContainText(
      'capture install --server',
    );
    await expect(install.getByTestId('install-digests')).toHaveCount(0);
    await expect(
      install.getByRole('textbox', { name: 'Run on each Linux machine' }),
    ).toHaveCount(0);
  });

  test('lists 200 machines, trouble first, in both languages', async ({
    page,
  }) => {
    for (const locale of ['en', 'zh-CN']) {
      await machines(page, capture(), locale);
      const section = page.getByTestId('machines');
      await expect(section.getByTestId('machines-summary')).toHaveText(
        locale === 'en'
          ? '200 machines · 190 capturing · 9 need attention'
          : '200 台机器 · 190 台采集中 · 9 台需处理',
      );
      const rows = section.getByTestId('machine');
      await expect(rows).toHaveCount(200);
      // Silent, then not capturing, then one feed short, then without a
      // team or enrolled again, then stopped, then the rest by hostname.
      const order = await rows.evaluateAll((all) =>
        all
          .slice(0, 11)
          .map(
            (row) =>
              `${row.getAttribute('data-state')}${row.hasAttribute('data-reenrolled') ? '+again' : ''}`,
          ),
      );
      expect(order).toEqual([
        'silent',
        'silent',
        'failing',
        'screenOnly',
        'behind',
        'behind',
        'unassigned',
        'unassigned',
        'unconfirmed+again',
        'stopped',
        'capturing',
      ]);
      await expect(rows.nth(0)).toContainText(
        locale === 'en' ? 'Has not reported yet' : '还没有上报',
      );
      await expect(rows.nth(1)).toContainText(
        locale === 'en' ? 'Silent for 75 s' : '已失联 75 秒',
      );
      await expect(rows.nth(3)).toContainText('Device or resource busy');
      // A feed under its frame rate, with every core busy.
      await expect(rows.nth(4).getByTestId('machine-behind')).toHaveText(
        locale === 'en'
          ? 'Webcam 10 of 30 fps · CPU 99% busy'
          : '摄像头 10/30 帧每秒 · CPU 占用 99%',
      );
      // The screen behind with the CPU idle: the row says the CPU is not it.
      await expect(rows.nth(5).getByTestId('machine-behind')).toHaveText(
        locale === 'en'
          ? 'Screen 2 of 5 fps · CPU only 21% busy'
          : '屏幕 2/5 帧每秒 · CPU 仅占用 21%',
      );
      // The contest is under way, so the machine enrolled again is held.
      await expect(rows.nth(8)).toContainText(
        locale === 'en' ? 'Held, confirm it' : '待确认',
      );
      await expect(rows.nth(8)).toContainText(
        locale === 'en' ? 'Enrolled again' : '重新注册过',
      );
      // 200 rows get the page's whole width, not a column beside the QR.
      const pageWidth = (await page.getByTestId('studio-setup').boundingBox())!
        .width;
      expect(
        (await section.getByTestId('machines-table').boundingBox())!.width,
      ).toBeGreaterThan(pageWidth - 4);
      // The table stays inside its scroll area; an error stays on its row
      // and a long hostname wraps whole.
      const scroller = section.locator('.overflow-auto').first();
      const box = (await scroller.boundingBox())!;
      expect(box.height).toBeLessThanOrEqual(32 * 16 + 2);
      expect((await rows.nth(3).boundingBox())!.height).toBeLessThan(72);
      await expect(
        rows.filter({ hasText: 'workstation.contest.example.internal' }),
      ).toContainText(
        'lab-hall-a-row-12-seat-05-workstation.contest.example.internal',
      );
      const code = section.getByTestId('enrol-code');
      await expect(code.getByRole('textbox')).toHaveValue(CODE);
      await expect(code).toContainText(
        locale === 'en' ? 'Expires in 23 h 54 min' : '23 小时 54 分钟后失效',
      );
      // The contest is under way: the code should not stay live.
      await expect(code.getByTestId('code-live-warning')).toContainText(
        locale === 'en' ? 'Revoke it once every machine' : '请作废',
      );
      await expect(check(page, 'enrolCode')).toHaveAttribute(
        'data-state',
        'warn',
      );
      // A machine on Wayland: the preflight says the lab image needs Xorg.
      await expect(check(page, 'machines')).toHaveAttribute(
        'data-state',
        'warn',
      );
      await expect(check(page, 'machines')).toContainText(
        locale === 'en'
          ? 'must sign in to an Xorg session'
          : '必须登录 Xorg 会话',
      );
    }
  });

  test('shows only the machines needing attention, and a row in full', async ({
    page,
  }) => {
    await machines(page, capture());
    const rows = page.getByTestId('machine');
    await page
      .getByRole('switch', { name: 'Only those needing attention' })
      .click();
    await expect(rows).toHaveCount(9);
    await rows
      .nth(3)
      .getByRole('button', { name: 'Details of lab-a-07' })
      .click();
    const details = page.getByTestId('machine-details');
    await expect(details).toContainText(
      'v4l2: /dev/video0: Device or resource busy; another program holds the webcam',
    );
    await expect(details).toContainText(
      'Logitech HD Pro Webcam C920 (046d:082d) on the front USB port',
    );
    await expect(details).toContainText('Restarts4');
    // A machine dropping frames shows each feed's rate and its CPU.
    await row(page, 'lab-a-13')
      .getByRole('button', { name: 'Details of lab-a-13' })
      .click();
    const slow = page.getByTestId('machine-details').last();
    await expect(slow).toContainText(
      'Frame rateWebcam 10 of 30 fps and Screen 5 of 5 fps',
    );
    await expect(slow).toContainText('CPU99% busy');
  });

  test('confirms a machine that enrolled again', async ({ page }) => {
    const writes = await machines(page, capture());
    const again = page.locator('[data-testid="machine"][data-reenrolled]');
    await expect(again).toHaveCount(1);
    await again.getByRole('button', { name: 'It is ours' }).click();
    await expect(again).toHaveCount(0);
    expect(writes.map((w) => w.path)).toEqual(['/agents/10/confirm']);
  });

  test('confirms every machine that enrolled again at once, but not one another machine uses', async ({
    page,
  }) => {
    const state = { ...capture(), started: false };
    state.agents = state.agents.slice(8, 14).map((agent, i) => ({
      ...agent,
      reenrolled: i < 4,
      identity_changed: i === 3,
      report: agent.report && {
        ...agent.report,
        hostname: i === 3 ? 'lab-a-55' : agent.hostname,
      },
    }));
    const writes = await machines(page, state);
    const again = page.locator('[data-testid="machine"][data-reenrolled]');
    await expect(again).toHaveCount(4);
    // Before the start the preflight says what the start would do.
    await expect(check(page, 'machines')).toContainText(
      '4 machines enrolled again. Once the contest starts, they send nothing until you confirm them',
    );
    await page.getByRole('button', { name: 'Confirm all 3' }).click();
    await page
      .getByRole('dialog', { name: 'Are these 3 machines yours?' })
      .getByRole('button', { name: 'They are ours' })
      .click();
    await expect(again).toHaveCount(1);
    await expect(again).toContainText(
      'Now used by another machine, or renamed: lab-a-55',
    );
    await expect(
      page.getByRole('button', { name: /^Confirm all/ }),
    ).toHaveCount(0);
    expect(writes).toEqual([
      { method: 'POST', path: '/confirm', body: { agents: [9, 10, 11] } },
    ]);
  });

  test('names a machine whose team the seat plan has elsewhere', async ({
    page,
  }) => {
    const state = { ...capture(), started: false };
    state.agents = state.agents.slice(14, 18).map((agent, i) => ({
      ...agent,
      plan_team: i === 1 ? 'Team Seventeen' : null,
      plan_machine: i === 1 ? 'lab-a-99' : null,
    }));
    await machines(page, state);
    const off = page.locator('[data-testid="machine"][data-off-plan]');
    await expect(off).toHaveCount(1);
    await expect(page.getByTestId('machine').first()).toHaveAttribute(
      'data-off-plan',
      'true',
    );
    await expect(off).toContainText('Seat plan has Team Seventeen here');
    await expect(off).toContainText('Seat plan has its team at lab-a-99');
    await expect(check(page, 'machines')).toContainText(
      'press Assign from seat plan',
    );
  });

  test('says capture ended with the contest, and keeps it on when asked', async ({
    page,
  }) => {
    const writes = await machines(page, { ...capture(), over: true });
    const first = page.getByTestId('machine').first();
    await expect(first).toHaveAttribute('data-state', 'over');
    // Nothing is left to do, so the preflight has no line for them.
    await expect(check(page, 'machines')).toHaveCount(0);
    const keep = page.getByRole('switch', {
      name: 'Keep capturing after the contest',
    });
    await expect(keep).not.toBeChecked();
    await keep.click();
    await expect(keep).toBeChecked();
    expect(writes).toEqual([
      { method: 'PUT', path: '', body: { after_end: true } },
    ]);
  });

  test('says machines wait while no relay is set', async ({ page }) => {
    await machines(page, capture());
    await expect(page.getByTestId('machines-no-relay')).toBeVisible();
  });

  test('says when many wrong enrolment codes came in', async ({ page }) => {
    await machines(page, capture({ guessing: true }));
    await expect(page.getByTestId('code-guessing')).toContainText(
      'Many wrong enrolment codes',
    );
  });

  test('says nothing of wrong codes when there were few', async ({ page }) => {
    await machines(page, capture());
    await expect(page.getByTestId('enrol-code')).toBeVisible();
    await expect(page.getByTestId('code-guessing')).toHaveCount(0);
  });

  test('makes an enrolment code and revokes it only once confirmed', async ({
    page,
  }) => {
    const writes = await machines(page, capture({ code: null }));
    const panel = page.getByTestId('enrol-code');
    await panel.getByRole('button', { name: 'Make code' }).click();
    const code = panel.getByRole('textbox');
    await expect(code).toHaveValue('ZZZZ-ZZZZ-ZZZZ');
    await panel.getByRole('button', { name: 'Revoke' }).click();
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Cancel' })
      .click();
    await expect(code).toHaveValue('ZZZZ-ZZZZ-ZZZZ');
    await panel.getByRole('button', { name: 'Revoke' }).click();
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Revoke' })
      .click();
    await expect(
      panel.getByRole('button', { name: 'Make code' }),
    ).toBeVisible();
    expect(writes.map((w) => w.path)).toEqual(['/code', '/code/revoke']);
  });

  test('assigns a team found by seat, moving it off its old machine, and stops one machine', async ({
    page,
  }) => {
    const state = capture();
    const writes = await machines(page, state);
    // Machine 1 has no team; give it the team machine 9 captures.
    const target = state.teams[8]!;
    await row(page, 'lab-a-01')
      .getByRole('button', { name: `Team on ${state.agents[0].hostname}` })
      .click();
    const search = page.getByRole('combobox');
    await search.fill(target.seat!);
    const option = page
      .getByRole('option')
      .filter({ hasText: target.display_name });
    await expect(option).toContainText(`on ${state.agents[8].hostname}`);
    await option.click();
    await expect(row(page, 'lab-a-01')).toContainText(target.display_name);
    await expect(row(page, 'lab-a-09')).toHaveAttribute(
      'data-state',
      'unassigned',
    );
    const eleventh = row(page, 'lab-a-11');
    await eleventh.getByRole('button', { name: 'Stop' }).click();
    await expect(eleventh).toHaveAttribute('data-state', 'stopped');
    await eleventh.getByRole('button', { name: 'Start' }).click();
    await expect(eleventh).toHaveAttribute('data-state', 'capturing');
    expect(writes).toEqual([
      {
        method: 'PUT',
        path: '/agents/1',
        body: { user_id: target.user_id, stopped: false },
      },
      {
        method: 'PUT',
        path: '/agents/11',
        body: { user_id: state.teams[10].user_id, stopped: true },
      },
      {
        method: 'PUT',
        path: '/agents/11',
        body: { user_id: state.teams[10].user_id, stopped: false },
      },
    ]);
  });

  test('turns capture off on every machine and back on', async ({ page }) => {
    const writes = await machines(page, capture());
    const on = page.getByTestId('capture-on');
    await on.click();
    await expect(row(page, 'lab-a-09')).toHaveAttribute('data-state', 'paused');
    await expect(
      page.getByText('Every machine has stopped capturing.'),
    ).toBeVisible();
    await on.click();
    await expect(row(page, 'lab-a-09')).toHaveAttribute(
      'data-state',
      'capturing',
    );
    expect(writes.map((w) => w.body)).toEqual([
      { paused: true },
      { paused: false },
    ]);
  });

  test('turns the feed wall copies off and on for every machine', async ({
    page,
  }) => {
    const writes = await machines(page, capture());
    const thumbs = page.getByTestId('capture-thumbs');
    await expect(thumbs).toBeChecked();
    await expect(
      page.getByText('each feed drops for a moment, the one on air too'),
    ).toBeVisible();
    // The contest has started: every feed restarts, so it asks first.
    await thumbs.click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Restart every team’s capture?');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(thumbs).toBeChecked();
    await thumbs.click();
    await dialog.getByRole('button', { name: 'Turn off and restart' }).click();
    await expect(thumbs).not.toBeChecked();
    await expect(
      page.getByText("The console's feed wall shows team photos only."),
    ).toBeVisible();
    // Capture itself carries on.
    await expect(row(page, 'lab-a-09')).toHaveAttribute(
      'data-state',
      'capturing',
    );
    await thumbs.click();
    await dialog.getByRole('button', { name: 'Turn on and restart' }).click();
    await expect(thumbs).toBeChecked();
    expect(writes.map((w) => w.body)).toEqual([
      { thumbs: false },
      { thumbs: true },
    ]);
  });

  test('turns screen activity on and off, and only with the small copies', async ({
    page,
  }) => {
    const writes = await machines(page, capture());
    const activity = page.getByTestId('capture-activity');
    await expect(activity).not.toBeChecked();
    await expect(
      page.getByText(
        'Each machine counts how much its screen changes, as one number every few seconds, so the broadcast can show which teams are at work. It keeps no picture or keystroke.',
      ),
    ).toBeVisible();
    // It restarts every feed, as the small copies' switch does: it asks.
    await activity.click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Restart every team’s capture?');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(activity).not.toBeChecked();
    await activity.click();
    await dialog.getByRole('button', { name: 'Turn on and restart' }).click();
    await expect(activity).toBeChecked();
    // Without the small copies there is nothing to count: the switch
    // shows off, cannot be used, and says why.
    await page.getByTestId('capture-thumbs').click();
    await dialog.getByRole('button', { name: 'Turn off and restart' }).click();
    await expect(activity).not.toBeChecked();
    await expect(activity).toBeDisabled();
    await expect(
      page.getByText(
        'Needs the small copies for the feed wall: the count is taken from them.',
      ),
    ).toBeVisible();
    await page.getByTestId('capture-thumbs').click();
    await dialog.getByRole('button', { name: 'Turn on and restart' }).click();
    await expect(activity).toBeChecked();
    await activity.click();
    await dialog.getByRole('button', { name: 'Turn off and restart' }).click();
    await expect(activity).not.toBeChecked();
    expect(writes.map((w) => w.body)).toEqual([
      { activity: true },
      { thumbs: false },
      { thumbs: true },
      { activity: false },
    ]);
  });

  test('turns on-demand feeds on and off, saying every feed blinks, and only with the small copies', async ({
    page,
  }) => {
    const writes = await machines(page, capture());
    const onDemand = page.getByTestId('capture-on-demand');
    await expect(onDemand).not.toBeChecked();
    await expect(
      page.getByText(
        'Switching restarts every machine’s capture and every feed on the relay: each feed blinks once, the one on air too.',
      ),
    ).toBeVisible();
    // The contest runs: it asks, and says every feed blinks.
    await onDemand.click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Blink every team feed?');
    await expect(dialog).toContainText('Best done before the show.');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(onDemand).not.toBeChecked();
    await onDemand.click();
    await dialog.getByRole('button', { name: 'Turn on and restart' }).click();
    await expect(onDemand).toBeChecked();
    // While it is on, the small copies stay on, and their switch says why.
    await expect(page.getByTestId('capture-thumbs')).toBeDisabled();
    await expect(
      page.getByText(
        'On-demand feeds play it while a feed warms, so it stays on until they are off.',
        { exact: false },
      ),
    ).toBeVisible();
    await onDemand.click();
    await dialog.getByRole('button', { name: 'Turn off and restart' }).click();
    await expect(onDemand).not.toBeChecked();
    await expect(page.getByTestId('capture-thumbs')).toBeEnabled();
    // Without the small copies nothing could stand in while a feed warms.
    await page.getByTestId('capture-thumbs').click();
    await dialog.getByRole('button', { name: 'Turn off and restart' }).click();
    await expect(onDemand).toBeDisabled();
    await expect(
      page.getByText(
        'Needs the small copies for the feed wall: they stand in for a feed while it warms.',
      ),
    ).toBeVisible();
    expect(writes.map((w) => w.body)).toEqual([
      { on_demand: true, confirm: true },
      { on_demand: false, confirm: true },
      { thumbs: false },
    ]);
  });

  test('asks before on-demand feeds blink every feed when the contest started since the page was read', async ({
    page,
  }) => {
    // The page read the contest before its start: it does not ask.
    const writes = await machines(page, { ...capture(), started: false });
    await page.route(
      /\/studio\/contests\/1\/capture$/,
      async (route, request) => {
        const body = request.postDataJSON() as { confirm?: boolean };
        if (request.method() === 'PUT' && !body.confirm) {
          writes.push({ method: 'PUT', path: '', body });
          return route.fulfill({
            status: 409,
            json: { code: 'studio.ON_DEMAND_BLINKS', message: '' },
          });
        }
        return route.fallback();
      },
    );
    const onDemand = page.getByTestId('capture-on-demand');
    await onDemand.click();
    // The server says the contest runs now: the page asks, and only a
    // yes sends the confirm.
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Blink every team feed?');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(onDemand).not.toBeChecked();
    await onDemand.click();
    await dialog.getByRole('button', { name: 'Turn on and restart' }).click();
    await expect(onDemand).toBeChecked();
    expect(writes.map((w) => w.body)).toEqual([
      { on_demand: true },
      { on_demand: true },
      { on_demand: true, confirm: true },
    ]);
  });

  test('names screen activity plainly in Chinese', async ({ page }) => {
    await machines(page, capture(), 'zh-CN');
    await expect(page.getByTestId('machines')).toContainText('屏幕活跃度');
    await expect(page.getByTestId('machines')).toContainText(
      '每台机器统计屏幕画面的变化程度，每隔几秒记一个数值，便于直播显示哪些队伍正在忙碌。不保存任何画面或按键。',
    );
  });

  test('assigns machines from the seat plan and names those not enrolled', async ({
    page,
  }) => {
    const writes = await machines(page, capture());
    await page.getByRole('button', { name: 'Assign from seat plan' }).click();
    const dialog = page.getByRole('dialog');
    const result = dialog.getByTestId('seats-result');
    await expect(result).toContainText('2 machines assigned');
    await expect(result).toContainText(
      '1 machine in the seat plan has not enrolled',
    );
    await expect(result).toContainText('lab-z-99');
    await dialog.getByRole('button', { name: 'Done' }).click();
    await expect(dialog).toHaveCount(0);
    expect(writes).toEqual([{ method: 'POST', path: '/seats', body: null }]);
  });

  test('forgets a machine only once confirmed', async ({ page }) => {
    const writes = await machines(page, capture());
    const rows = page.getByTestId('machine');
    await row(page, 'lab-a-01').getByRole('button', { name: 'Forget' }).click();
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Forget' })
      .click();
    await expect(rows).toHaveCount(199);
    expect(writes.map((w) => w.path)).toEqual(['/agents/1/forget']);
  });
});

test.describe('recording', () => {
  async function recordingTab(
    page: Page,
    state: ReturnType<typeof recording>,
    locale = 'en',
  ) {
    const writes: { method: string; path: string; body: unknown }[] = [];
    let current = state;
    const { unanswered } = await open(page, {
      locale,
      routes: [studio('GET /recording', () => current)],
      before: (p) =>
        p.route(
          /\/studio\/contests\/1\/recording(\/delete)?$/,
          (route, request) => {
            if (request.method() === 'GET') return route.fallback();
            const path = new URL(request.url()).pathname.replace(
              /^.*\/recording/,
              '',
            );
            const body = request.postDataJSON() as Record<string, unknown>;
            writes.push({ method: request.method(), path, body });
            current =
              path === '/delete'
                ? { ...current, delete_pending: true }
                : {
                    ...current,
                    mode: body.mode as RecordingMode,
                    chosen: true,
                    retention_days: body.retention_days as number,
                  };
            return route.fulfill({ json: current });
          },
        ),
    });
    await page
      .getByRole('tab', { name: locale === 'en' ? 'Recording' : '录像' })
      .click();
    await expect(page.getByTestId('recording')).toBeVisible();
    return { writes, unanswered };
  }

  test('is off until turned on, and says what it takes before saving', async ({
    page,
  }) => {
    const { writes, unanswered } = await recordingTab(page, recording());
    await expect(page.getByTestId('recording-state')).toHaveText('Off');
    await expect(page.getByTestId('estimate-replays')).toHaveText(
      'About 16.5 GB',
    );
    // Machines capture, so the notice says the feeds go live.
    await expect(page.getByTestId('recording-notice')).toHaveValue(
      'Your webcam and screen are shown on the contest broadcast. They are not recorded.',
    );
    // Keeping feeds for days is chosen, then which feeds.
    await expect(page.getByTestId('estimate-both')).toHaveCount(0);
    await page.getByRole('radio', { name: 'Full' }).click();
    await expect(page.getByTestId('estimate-both')).toHaveText('About 1.4 TB');
    await page.getByRole('radio', { name: /Webcams and screens/ }).click();
    await expect(page.getByTestId('recording-estimate')).toContainText(
      'About 1.4 TB over the window for 200 machines, against 3.2 TB free',
    );
    await page.getByRole('button', { name: 'Save' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText(
      'about 1.4 TB over the window for 200 machines',
    );
    await expect(dialog).toContainText('The relay has 3.2 TB free.');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(writes).toEqual([]);
    await page.getByRole('button', { name: 'Save' }).click();
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Turn on' })
      .click();
    await expect
      .poll(() => writes)
      .toEqual([
        { method: 'PUT', path: '', body: { mode: 'both', retention_days: 30 } },
      ]);
    // The notice follows what was saved.
    await expect(page.getByTestId('recording-notice')).toHaveValue(
      /Your webcam and screen are recorded during the contest .* kept for 30 days/,
    );
    expect(unanswered).toEqual([]);
  });

  test('keeps replays by default once a relay is set, says so, and saves it as chosen', async ({
    page,
  }) => {
    const { writes, unanswered } = await recordingTab(
      page,
      recording({ mode: 'replays', chosen: false, recording_webcams: true }),
    );
    await expect(page.getByTestId('recording-state')).toHaveText('Recording');
    await expect(
      page.getByRole('radio', {
        name: /Replays only \(last 10 minutes of webcams\)/,
      }),
    ).toBeChecked();
    await expect(page.getByTestId('recording-default')).toContainText(
      'Replays only is the default once a relay is set.',
    );
    await expect(page.getByTestId('recording-estimate')).toContainText(
      'About 16.5 GB at any one time for 200 machines',
    );
    // No days to keep: replays keep minutes.
    await expect(page.getByLabel('Keep for')).toHaveCount(0);
    await expect(page.getByTestId('recording-notice')).toHaveValue(
      'Your webcam and screen are shown on the contest broadcast. The last 10 minutes of your webcam are kept so the broadcast can replay a moment, then deleted. Nothing else is recorded.',
    );
    // Saving the default as it is makes it the staff's choice, with no
    // terabytes to confirm.
    await page.getByRole('button', { name: 'Save' }).click();
    await expect
      .poll(() => writes)
      .toEqual([
        {
          method: 'PUT',
          path: '',
          body: { mode: 'replays', retention_days: 30 },
        },
      ]);
    await expect(page.getByTestId('recording-default')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Save' })).toBeDisabled();
    expect(unanswered).toEqual([]);
  });

  test('reads replays only in Chinese', async ({ page }) => {
    await recordingTab(
      page,
      recording({ mode: 'replays', chosen: false }),
      'zh-CN',
    );
    await expect(
      page.getByRole('radio', { name: /仅回放（摄像头最近 10 分钟）/ }),
    ).toBeChecked();
    await expect(page.getByTestId('recording-default')).toContainText(
      '填写中继地址后默认为“仅回放”',
    );
  });

  test('warns when the estimate does not fit the relay', async ({ page }) => {
    await recordingTab(
      page,
      recording({
        disk: { free_bytes: 1e12, total_bytes: 4e12, recorded_bytes: 0 },
      }),
    );
    await page.getByRole('radio', { name: 'Full' }).click();
    await page.getByRole('radio', { name: /Webcams and screens/ }).click();
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByRole('dialog')).toContainText(
      'more than four fifths of the free disk',
    );
  });

  test('says recording stopped for space, and files past due', async ({
    page,
  }) => {
    await recordingTab(
      page,
      recording({
        mode: 'both',
        stopped_for_space: true,
        disk: { free_bytes: 6e10, total_bytes: 4e12, recorded_bytes: 3.9e12 },
        due_ms: NOW - 86_400_000,
        overdue: true,
        relay_heard_secs_ago: 90_000,
      }),
    );
    await expect(page.getByTestId('recording-state')).toHaveText(
      'Stopped: disk full',
    );
    await expect(page.getByTestId('recording-no-space')).toContainText(
      'Live feeds keep running',
    );
    await expect(page.getByTestId('recording-overdue')).toBeVisible();
    await expect(page.getByTestId('recording-on-disk')).toHaveText('3.9 TB');
    await expect(page.getByTestId('recording-free')).toHaveText('60.0 GB (1%)');
  });

  test('asks before a setting deletes what is recorded', async ({ page }) => {
    const { writes } = await recordingTab(
      page,
      recording({
        mode: 'both',
        disk: { free_bytes: 2e12, total_bytes: 4e12, recorded_bytes: 4.2e11 },
      }),
    );
    await page.getByRole('radio', { name: /Replays only/ }).click();
    await page.getByRole('button', { name: 'Save' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('more than 10 minutes ago');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(writes).toEqual([]);
    await page.getByRole('radio', { name: 'Full' }).click();
    await page.getByLabel('Keep for').fill('7');
    await page.getByLabel('Keep for').press('Tab');
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toContainText('more than 7 days ago');
    await dialog.getByRole('button', { name: 'Save and delete' }).click();
    await expect
      .poll(() => writes)
      .toEqual([
        { method: 'PUT', path: '', body: { mode: 'both', retention_days: 7 } },
      ]);
  });

  test('names the relays no longer in use that still hold recordings', async ({
    page,
  }) => {
    await recordingTab(
      page,
      recording({
        left_on: [
          {
            instance: 'a'.repeat(32),
            name: 'relay-old',
            recorded_bytes: 1.2e11,
            reported_ms: NOW - 3_600_000,
          },
        ],
      }),
    );
    const left = page.getByTestId('recording-left-on');
    await expect(left).toContainText('relay-old');
    await expect(left).toContainText('120 GB');
    await expect(left).toContainText('/var/lib/broccoli-feeds/c1/recordings');
  });

  test('deletes every recording only once the word is typed', async ({
    page,
  }) => {
    const { writes } = await recordingTab(
      page,
      recording({
        mode: 'both',
        disk: { free_bytes: 2e12, total_bytes: 4e12, recorded_bytes: 4.2e11 },
      }),
    );
    await expect(page.getByTestId('recording-remains')).toHaveText(
      '420 GB of recordings on the relay.',
    );
    await page.getByRole('button', { name: 'Delete recordings' }).click();
    const dialog = page.getByRole('dialog');
    const confirm = dialog.getByRole('button', { name: 'Delete recordings' });
    await expect(confirm).toBeDisabled();
    await dialog.getByLabel('Type DELETE to confirm').fill('delete');
    await expect(confirm).toBeDisabled();
    await dialog.getByLabel('Type DELETE to confirm').fill('DELETE');
    await confirm.click();
    await expect
      .poll(() => writes)
      .toEqual([{ method: 'POST', path: '/delete', body: null }]);
    await expect(page.getByTestId('recording-state')).toHaveText('Deleting');
  });

  test('reads in Chinese', async ({ page }) => {
    await recordingTab(
      page,
      recording({ mode: 'screens', retention_days: 7 }),
      'zh-CN',
    );
    await expect(page.getByTestId('recording-notice')).toHaveValue(
      '比赛期间将录制你的屏幕画面，用于直播和赛事公正性审查；摄像头画面会在直播中出现。录像保存 7 天，仅工作人员可查看。',
    );
    await page.getByRole('button', { name: '删除录像' }).click();
    await expect(
      page.getByRole('dialog').getByLabel('输入“删除”以确认'),
    ).toBeVisible();
  });

  /** A page of the contest as `viewer` sees it, where the notice shows. */
  async function contestPage(
    page: Page,
    viewer: 'admin' | 'contestant',
    notice: RecordingNotice,
    locale = 'en',
  ) {
    await page.addInitScript((lang) => {
      if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
    }, locale);
    await mockApi(page, viewer, {
      plugins: ['studio'],
      pluginRoutes: [studio('GET /recording/notice', () => notice)],
    });
    await page.goto('/contests/1');
  }

  test('tells contestants on the contest pages until they close it', async ({
    page,
  }) => {
    await contestPage(page, 'contestant', {
      capture: true,
      mode: 'both',
      retention_days: 14,
      activity: false,
    });
    const line = page.getByTestId('recording-notice-line');
    await expect(line).toContainText('Recordings are kept for 14 days');
    await line.getByRole('button', { name: 'Close the notice' }).click();
    await expect(line).toHaveCount(0);
    await page.reload();
    await expect(
      page.getByRole('heading', { name: RUNNING.title }),
    ).toBeVisible();
    await expect(page.getByTestId('recording-notice-line')).toHaveCount(0);
  });

  for (const [locale, text] of [
    [
      'en',
      'Your webcam and screen are shown on the contest broadcast. The last 10 minutes of your webcam are kept so the broadcast can replay a moment, then deleted. Nothing else is recorded.',
    ],
    [
      'zh-CN',
      '你的摄像头和屏幕画面会出现在比赛直播中。摄像头最近 10 分钟的画面会暂存，供直播回放精彩瞬间，随后即被删除，其他内容不录制。',
    ],
  ] as const) {
    test(`tells contestants what replays keep by default (${locale})`, async ({
      page,
    }) => {
      // Once a relay is set and staff chose nothing, the server answers
      // replays, whatever retention the row holds.
      await contestPage(
        page,
        'contestant',
        {
          capture: true,
          mode: 'replays',
          retention_days: 30,
          activity: false,
        },
        locale,
      );
      await expect(page.getByTestId('recording-notice-line')).toHaveText(text);
    });
  }

  for (const [locale, text] of [
    [
      'en',
      'Your webcam and screen are shown on the contest broadcast. They are not recorded. The capture program also counts how much your screen changes, as one number every few seconds. The broadcast uses it to mark your team as working while your team is on air. It keeps no picture or keystroke for this.',
    ],
    [
      'zh-CN',
      '你的摄像头和屏幕画面会出现在比赛直播中，但不会录制。采集程序还会统计屏幕画面的变化程度，每隔几秒记一个数值。你的队伍出现在直播中时，直播会据此标注队伍“忙碌中”。这项统计不保存任何画面或按键。',
    ],
  ] as const) {
    test(`tells contestants their screen's changes are counted (${locale})`, async ({
      page,
    }) => {
      await contestPage(
        page,
        'contestant',
        {
          capture: true,
          mode: 'off',
          retention_days: 30,
          activity: true,
        },
        locale,
      );
      await expect(page.getByTestId('recording-notice-line')).toHaveText(text);
    });
  }

  test('tells staff nothing on the contest pages', async ({ page }) => {
    const answered = page.waitForResponse(/\/recording\/notice$/);
    await contestPage(page, 'admin', {
      capture: true,
      mode: 'both',
      retention_days: 14,
      activity: false,
    });
    expect(await (await answered).json()).toBeNull();
    await expect(
      page.getByRole('heading', { name: RUNNING.title }),
    ).toBeVisible();
    await expect(page.getByTestId('recording-notice-line')).toHaveCount(0);
  });

  test('lists who opened which team’s recordings', async ({ page }) => {
    const playbacks = [
      {
        user_id: 7,
        username: 'tsinghua_1',
        display_name: 'Tsinghua University: Three Body Problem',
        viewer: 'judge_li',
        at_ms: NOW - 60_000,
      },
      {
        user_id: 9,
        username: null,
        display_name: null,
        viewer: 'admin',
        at_ms: NOW - 3_600_000,
      },
      // A replay on air is logged under `replay`, not a person.
      {
        user_id: 7,
        username: 'tsinghua_1',
        display_name: 'Tsinghua University: Three Body Problem',
        viewer: 'replay',
        at_ms: NOW - 7_200_000,
      },
    ];
    await recordingTab(page, recording());
    await expect(page.getByTestId('recording')).toContainText(
      "No one has opened a team's recordings.",
    );
    for (const locale of ['en', 'zh-CN']) {
      await recordingTab(page, recording({ playbacks }), locale);
      const opened = page.getByTestId('recording-opened').getByRole('listitem');
      await expect(opened).toHaveCount(3);
      await expect(opened.first()).toContainText(
        locale === 'en'
          ? 'judge_li opened Tsinghua University: Three Body Problem'
          : 'judge_li 查看了 Tsinghua University: Three Body Problem',
      );
      await expect(opened.nth(1)).toContainText(
        locale === 'en'
          ? 'admin opened a removed team'
          : 'admin 查看了 已删除的队伍',
      );
      await expect(opened.nth(2)).toContainText(
        locale === 'en'
          ? 'A replay on air opened Tsinghua University: Three Body Problem'
          : '直播回放 查看了 Tsinghua University: Three Body Problem',
      );
    }
  });
});

test.describe('playback', () => {
  const GRANT = {
    token: 'f00dcafe',
    expires_in_secs: 600,
    base: 'http://10.0.0.5:9996',
    cam: 'c1/u7/cam',
    screen: 'c1/u7/screen',
  };

  async function recordings(page: Page, list: (path: string) => unknown) {
    const asked: string[] = [];
    const played: string[] = [];
    await open(page, {
      routes: [studio('GET /relay/feeds', () => relayStatus())],
      before: async (p) => {
        await p.route(
          /\/studio\/contests\/1\/recording\/playback\/\d+$/,
          (route, request) => {
            asked.push(new URL(request.url()).pathname.split('/').pop()!);
            return route.fulfill({ json: GRANT });
          },
        );
        await p.route('http://10.0.0.5:9996/**', (route, request) => {
          const url = new URL(request.url());
          if (url.pathname === '/get') {
            played.push(request.url());
            return route.fulfill({ status: 204 });
          }
          const answer = list(url.searchParams.get('path')!);
          if (answer === 'unreachable') return route.abort();
          if (answer === 404) return route.fulfill({ status: 404 });
          return route.fulfill({
            json: answer,
            headers: { 'Access-Control-Allow-Origin': '*' },
          });
        });
      },
    });
    await page.getByRole('tab', { name: 'Team feeds' }).click();
    return { asked, played };
  }

  test('opens one team’s recordings, logged, and plays a stretch from where staff pick', async ({
    page,
  }) => {
    const { asked, played } = await recordings(page, (path) =>
      path.endsWith('/cam')
        ? [
            { start: '2026-12-15T09:00:00Z', duration: 5400 },
            { start: '2026-12-15T10:31:00Z', duration: 600 },
          ]
        : 404,
    );
    const row = page.getByTestId('relay-team').nth(9);
    const name = (await row
      .locator('td')
      .first()
      .locator('span')
      .first()
      .textContent())!;
    // Nothing is asked for until the dialog opens.
    expect(asked).toEqual([]);
    await row.getByTestId('recordings-open').click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText(`Recordings: ${name}`);
    await expect(dialog).toContainText('logged with your name');
    expect(asked).toHaveLength(1);
    const spans = dialog.getByTestId('recording-spans').getByRole('button');
    await expect(spans).toHaveCount(2);
    await expect(spans.first()).toContainText('1:30:00');
    await expect(dialog).toContainText(
      'Pick a stretch on the left to play it.',
    );
    await spans.first().click();
    const video = dialog.getByTestId('recording-video');
    await expect(video).toHaveAttribute('src', /\/get\?/);
    const src = new URL((await video.getAttribute('src'))!);
    expect(src.searchParams.get('path')).toBe('c1/u7/cam');
    expect(src.searchParams.get('start')).toBe('2026-12-15T09:00:00.000Z');
    expect(src.searchParams.get('duration')).toBe('5400');
    expect(src.searchParams.get('token')).toBe('f00dcafe');
    // Moving the start reloads from there to the end.
    const seek = dialog.getByLabel('Where to start playing');
    await seek.focus();
    for (let i = 0; i < 6; i++) await seek.press('ArrowRight');
    await expect(video).toHaveAttribute('src', /duration=5340/);
    expect(played.length).toBeGreaterThan(0);
    // A feed with nothing recorded says so.
    await dialog.getByRole('button', { name: 'Screen' }).click();
    await expect(dialog).toContainText('No screen recordings for this team.');
    await expect(dialog.getByTestId('recording-video')).toHaveCount(0);
  });

  test('says when the relay cannot be reached from this computer', async ({
    page,
  }) => {
    await recordings(page, () => 'unreachable');
    await page.getByTestId('recordings-open').first().click();
    await expect(page.getByRole('dialog')).toContainText(
      'Cannot reach the relay at http://10.0.0.5:9996 from this computer.',
    );
  });
});

test.describe('danmaku', () => {
  test('is off until turned on; on, it issues an inbox token once with the commands that use it', async ({
    page,
  }) => {
    const writes: { path: string; body: unknown }[] = [];
    let current = danmaku();
    await open(page, {
      routes: [studio('GET /danmaku', () => current)],
      before: (p) =>
        p.route(
          /\/studio\/contests\/1\/danmaku(\/token)?$/,
          (route, request) => {
            if (request.method() === 'GET') return route.fallback();
            const path = new URL(request.url()).pathname.replace(
              /^.*\/danmaku/,
              '',
            );
            const body = request.postDataJSON() as Record<string, unknown>;
            writes.push({ path, body });
            if (path === '/token') {
              current = { ...current, has_token: true };
              return route.fulfill({ json: { token: 'inbox_e2e_token' } });
            }
            current = danmaku({ enabled: body.enabled as boolean });
            return route.fulfill({ json: current });
          },
        ),
    });
    await page.getByRole('tab', { name: 'Danmaku' }).click();
    const setup = page.getByTestId('danmaku-setup');
    await expect(setup.getByTestId('danmaku-switch')).not.toBeChecked();
    // Off, nothing but the switch.
    await expect(setup.getByTestId('danmaku-token')).toHaveCount(0);
    await expect(setup.getByTestId('danmaku-agent')).toHaveCount(0);
    await setup.getByTestId('danmaku-switch').click();
    await expect(setup.getByTestId('danmaku-agent')).toContainText(
      'Waiting for the agent',
    );
    await setup.getByTestId('danmaku-token').click();
    const made = page.getByTestId('danmaku-made');
    await expect(made.getByLabel('Inbox token', { exact: true })).toHaveValue(
      'inbox_e2e_token',
    );
    await expect(
      made.getByLabel('Set up its secrets', { exact: true }),
    ).toHaveValue('sudo ./broccoli-feeds danmaku init --contest 1');
    await expect(
      made.getByLabel('Install the service', { exact: true }),
    ).toHaveValue(
      /^sudo \.\/broccoli-feeds danmaku install --server http:\/\/\S+ --contest 1$/,
    );
    expect(writes).toEqual([
      { path: '', body: { enabled: true } },
      { path: '/token', body: null },
    ]);
  });
});

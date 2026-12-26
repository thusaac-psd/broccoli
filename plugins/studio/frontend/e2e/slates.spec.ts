import {
  expect,
  mockApi,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import type { Floor, Venue } from '../src/contract.gen';
import { board, broadcastKey, FEED, floor, png, show } from './data';
import { keyOf, studio } from './studio';

// The slate editor: blocks dragged on the real renderer, snapping to each
// other with guides, undone and redone, and a refused save that keeps the
// editor's copy.

const KEY = keyOf('overlay', 'console');
const at = (path: string) => new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`);
const BASE = '/api/v1/p/studio/api/plugins/studio/contests/1/slates';

const text = (id: string, x: number, y: number, words: string) => ({
  id,
  x,
  y,
  w: 400,
  h: 96,
  kind: 'text',
  props: {
    text: words,
    role: 'title',
    align: 'start',
    weight: 'bold',
    colour: 'paper',
  },
});

const hash = (c: string) => c.repeat(64);
/** The contest's pictures: a light wordmark-like logo, a dark sponsor
    logo, a light one, and a background. */
const LOGO_HASH = hash('a');
const DARK_HASH = hash('b');
const LIGHT_HASH = hash('c');
const BG_HASH = hash('d');
const PICTURES: Record<string, Buffer> = {
  [LOGO_HASH]: png(240, 120, (x, y) =>
    Math.abs(x - 120) < 100 && Math.abs(y - 60) < 40
      ? [212, 167, 44]
      : [243, 241, 236],
  ),
  // Cut out of its picture, as the light one is: dark stripes on nothing.
  [DARK_HASH]: png(200, 100, (x, y) =>
    y < 20 || y >= 80
      ? [0, 0, 0, 0]
      : (x + y) % 40 < 20
        ? [20, 24, 40]
        : [40, 48, 80],
  ),
  // Cut out of its picture: light stripes on nothing.
  [LIGHT_HASH]: png(200, 100, (x, y) =>
    y < 20 || y >= 80
      ? [0, 0, 0, 0]
      : x % 50 < 25
        ? [250, 250, 250]
        : [220, 230, 240],
  ),
  [BG_HASH]: png(192, 108, (x, y) => [
    16 + Math.round((x / 192) * 30),
    22 + Math.round((y / 108) * 20),
    48 + Math.round((x / 192) * 40),
  ]),
};
/** What the server says of a picture it does not serve. */
const GONE = { code: 'NOT_FOUND', message: 'No such picture' };

/** What the server also keeps of every picture. */
const STORED = {
  content_type: 'image/png',
  size: 4_096,
  created_at: '2026-06-01T09:00:00Z',
};

const ASSETS = [
  { hash: LOGO_HASH, name: 'finals-logo.png', width: 240, height: 120 },
  { hash: DARK_HASH, name: 'acme-dark.png', width: 200, height: 100 },
  { hash: LIGHT_HASH, name: 'globex-white.png', width: 200, height: 100 },
  { hash: BG_HASH, name: 'stage-background.png', width: 1920, height: 1080 },
].map((asset) => ({ ...asset, ...STORED }));

/** The contest's slates as the mocked server keeps them. */
class FakeSlates {
  assets = [...ASSETS];
  deleted: string[] = [];
  kit: { version: number; kit: Record<string, unknown> } = {
    version: 0,
    kit: { sponsors: [], tone: 'dark' },
  };
  kitSaves: Record<string, unknown>[] = [];
  /** What the venue's screens show. */
  venue: Venue = { version: 0, plan: { groups: [] }, screens: [] };
  /** Where the teams sit. */
  floor: Floor = { places: [] };
  /** The contest's delivery feeds, as the feed lookup lists them. */
  feeds: unknown[] = [];
  /** The scene on program. */
  program = 'board';
  /** Uploads are refused as too large. */
  refuseUploads = false;
  saves: { version: number; slate: unknown }[] = [];
  /** Slates made, as the console sent them. */
  created: {
    name: string;
    slate: { blocks: { kind: string; props: Record<string, unknown> }[] };
  }[] = [];
  /** What a save waits for before the server takes it. */
  held: Promise<void> = Promise.resolve();
  /** The slate was deleted. */
  gone = false;
  /** Someone else saves first: the next save is refused. */
  theirs = false;
  slate: {
    id: number;
    name: string;
    version: number;
    slate: {
      theme: string;
      background: Record<string, unknown>;
      blocks: Record<string, unknown>[];
    };
  } = {
    id: 3,
    name: 'Welcome',
    version: 2,
    slate: {
      theme: 'default',
      background: { source: 'theme', fit: 'cover' },
      blocks: [
        text('a', 200, 200, 'Welcome to the finals'),
        text('b', 1000, 600, 'Starts at 13:00'),
      ],
    },
  };
}

async function open(page: Page, state = new FakeSlates(), locale = 'en') {
  const desk = 'venue-desk.feed.deliveries';
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.addInitScript((lang) => {
    if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
  }, locale);
  await mockApi(page, 'admin', {
    plugins: ['studio'],
    translations: { en: { [desk]: 'Balloons' }, 'zh-CN': { [desk]: '气球' } },
    pluginRoutes: [
      studio('GET /show', () => show(state.program, { slate: 3 })),
      ['GET', at(`${FEED}/board`), () => board(false)],
      studio('GET /floor', () => state.floor),
      studio('GET /venue', () => state.venue),
      ['GET', /^\/contests\/1\/feeds$/, () => state.feeds],
      [
        'GET',
        /^\/p\/venue-desk\/api\/plugins\/venue-desk\/contests\/1\/deliveries$/,
        () => ({ version: 'v0', deliveries: [] }),
      ],
      [
        'POST',
        /^\/contests\/1\/broadcast-keys$/,
        () => ({ key: KEY, broadcast_key: broadcastKey(9, 'console') }),
      ],
    ],
  });
  await page.route(
    /\/api\/v1\/contests\/1\/broadcast-assets$/,
    (route, request) => {
      if (request.method() !== 'POST') {
        return route.fulfill({ json: { assets: state.assets, max: 50 } });
      }
      const name = /filename="([^"]+)"/.exec(request.postData() ?? '')?.[1];
      if (state.refuseUploads) {
        return route.fulfill({
          status: 413,
          json: { code: 'PAYLOAD_TOO_LARGE', message: 'too large' },
        });
      }
      const asset = {
        hash: String(state.assets.length).padStart(64, 'e'),
        name: name ?? 'upload.png',
        width: 400,
        height: 200,
        ...STORED,
      };
      state.assets = [...state.assets, asset];
      return route.fulfill({ status: 201, json: asset });
    },
  );
  await page.route(
    /\/api\/v1\/contests\/1\/broadcast-assets\/[0-9a-f]{64}$/,
    (route, request) => {
      const picture = new URL(request.url()).pathname.split('/').pop()!;
      if (request.method() === 'DELETE') {
        state.deleted.push(picture);
        state.assets = state.assets.filter((a) => a.hash !== picture);
        return route.fulfill({ status: 204, body: '' });
      }
      if (request.headers()['x-broadcast-key'] !== KEY) {
        return route.fulfill({ status: 404, json: GONE });
      }
      const body = PICTURES[picture];
      if (!body) return route.fulfill({ status: 404, json: GONE });
      return route.fulfill({ body, contentType: 'image/png' });
    },
  );
  await page.route(
    /\/api\/v1\/p\/studio\/api\/plugins\/studio\/contests\/1\/kit$/,
    async (route, request) => {
      if (request.method() === 'PUT') {
        await state.held;
        const body = request.postDataJSON() as {
          version: number;
          kit: Record<string, unknown>;
        };
        if (body.version !== state.kit.version) {
          return route.fulfill({
            status: 409,
            json: { code: 'studio.KIT_CHANGED', message: '' },
          });
        }
        state.kit = { version: state.kit.version + 1, kit: body.kit };
        state.kitSaves.push(body.kit);
      }
      return route.fulfill({ json: state.kit });
    },
  );
  const summary = () => ({
    id: state.slate.id,
    name: state.slate.name,
    version: state.slate.version,
    changed_at_ms: 0,
    changed_by: 'admin',
    pictures: [
      ...new Set(
        JSON.stringify(state.slate.slate).match(/[0-9a-f]{64}/g) ?? [],
      ),
    ],
  });
  await page.route(new RegExp(`${BASE}$`), (route, request) => {
    if (request.method() === 'POST') {
      state.created.push(
        request.postDataJSON() as FakeSlates['created'][number],
      );
      return route.fulfill({ status: 201, json: state.slate });
    }
    return route.fulfill({
      json: { slates: state.gone ? [] : [summary()], max: 100 },
    });
  });
  await page.route(new RegExp(`${BASE}/3(\\?.*)?$`), async (route, request) => {
    if (request.method() === 'DELETE') {
      state.gone = true;
      return route.fulfill({ json: null });
    }
    if (state.gone) {
      return route.fulfill({
        status: 404,
        json: { code: 'studio.NO_SUCH_SLATE', message: '' },
      });
    }
    if (request.method() === 'PUT') {
      await state.held;
      const body = request.postDataJSON() as {
        version: number;
        name: string;
        slate: FakeSlates['slate']['slate'];
      };
      if (state.theirs) {
        state.theirs = false;
        state.slate.version += 1;
        return route.fulfill({
          status: 409,
          json: { code: 'studio.SLATE_CHANGED', message: '' },
        });
      }
      if (body.version !== state.slate.version) {
        return route.fulfill({
          status: 409,
          json: { code: 'studio.SLATE_CHANGED', message: '' },
        });
      }
      state.slate = {
        ...state.slate,
        name: body.name,
        version: state.slate.version + 1,
        slate: body.slate,
      };
      state.saves.push({ version: state.slate.version, slate: body.slate });
    }
    return route.fulfill({ json: state.slate });
  });
  await page.goto('/contests/1/studio/slates');
  await expect(page.locator('[data-edit-block="a"]')).toBeVisible();
  return state;
}

/** The canvas's scale: on-screen pixels per slate pixel. */
async function scale(page: Page) {
  const box = (await page.getByTestId('slate-canvas').boundingBox())!;
  return box.width / 1920;
}

/** Drags block `id` by (dx, dy) slate pixels, checking mid-drag with `during`. */
async function drag(
  page: Page,
  id: string,
  dx: number,
  dy: number,
  during?: () => Promise<void>,
) {
  const s = await scale(page);
  const box = (await page.locator(`[data-edit-block="${id}"]`).boundingBox())!;
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx * s, y + dy * s, { steps: 8 });
  await during?.();
  await page.mouse.up();
}

const field = (page: Page, name: string) =>
  page.getByLabel(name, { exact: true });

test.describe('slate editor', () => {
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'laid out at laptop width',
  );

  test('a dragged block snaps to another with a guide, and undo puts it back', async ({
    page,
  }) => {
    await open(page);
    // Within a few pixels of b's left edge: it lands on it exactly.
    await drag(page, 'a', 795, 0, async () => {
      await expect(page.locator('[data-guide="x"]').first()).toBeVisible();
    });
    await expect(page.locator('[data-guide]')).toHaveCount(0);
    await page.locator('[data-edit-block="a"]').click();
    await expect(field(page, 'X')).toHaveValue('1000');
    await expect(field(page, 'Y')).toHaveValue('200');
    await expect(page.getByTestId('slate-dirty')).toBeVisible();

    await page.keyboard.press('Control+z');
    await expect(field(page, 'X')).toHaveValue('200');
    await expect(page.getByTestId('slate-dirty')).toHaveCount(0);
    await page.keyboard.press('Control+y');
    await expect(field(page, 'X')).toHaveValue('1000');
  });

  test('a template becomes the contest’s own slate, in the user’s words', async ({
    page,
  }) => {
    const state = await open(page);
    await page.getByTestId('slate-menu').click();
    await page.getByRole('menuitem', { name: 'New from a template' }).click();
    const picker = page.getByTestId('slate-templates');
    await expect(picker.locator('[data-template]')).toHaveCount(13);
    // Each is drawn with the contest's own data.
    await expect(
      picker.locator('[data-template="starting-soon"] .bc-slate'),
    ).toBeVisible();
    await picker.getByRole('button', { name: 'Use Starting soon' }).click();
    await expect(picker).toHaveCount(0);
    await expect.poll(() => state.created.length).toBe(1);
    const made = state.created[0];
    expect(made.name).toBe('Starting soon');
    const texts = made.slate.blocks
      .filter((b) => b.kind === 'text')
      .map((b) => b.props);
    expect(texts.map((p) => p.text)).toEqual(['Starting soon']);
    expect(texts.every((p) => !('textKey' in p))).toBe(true);
  });

  test('arrow keys nudge the selection and Escape cancels a drag', async ({
    page,
  }) => {
    await open(page);
    await page.locator('[data-edit-block="b"]').click();
    await page.keyboard.press('ArrowLeft');
    await expect(field(page, 'X')).toHaveValue('999');
    await page.keyboard.press('Shift+ArrowUp');
    await expect(field(page, 'Y')).toHaveValue('590');

    await drag(page, 'b', -400, -300, async () => {
      await page.keyboard.press('Escape');
    });
    await expect(field(page, 'X')).toHaveValue('999');
    await expect(field(page, 'Y')).toHaveValue('590');
  });

  test('a save refused because someone saved first keeps the editor’s copy', async ({
    page,
  }) => {
    const state = await open(page);
    state.theirs = true;
    await drag(page, 'a', 400, 0);
    await page.getByTestId('slate-save').click();
    await expect(page.getByTestId('slate-conflict')).toBeVisible();
    expect(state.saves).toEqual([]);
    // The draft is still there behind the dialog.
    await expect(page.getByTestId('slate-dirty')).toBeVisible();

    await page.getByTestId('slate-save-over').click();
    await expect(page.getByTestId('slate-conflict')).toHaveCount(0);
    await expect(page.getByTestId('slate-dirty')).toHaveCount(0);
    expect(state.saves).toHaveLength(1);
    expect(state.saves[0]!.version).toBe(4);
    const moved = (
      state.saves[0]!.slate as { blocks: { id: string; x: number }[] }
    ).blocks.find((b) => b.id === 'a')!;
    expect(moved.x).toBe(600);
  });

  test('an edit made while a save is under way stays unsaved', async ({
    page,
  }) => {
    const state = await open(page);
    let take = () => {};
    state.held = new Promise((resolve) => (take = resolve));
    await page.locator('[data-edit-block="b"]').click();
    await page.keyboard.press('ArrowLeft');
    await page.getByTestId('slate-save').click();
    await page.keyboard.press('ArrowLeft');
    await expect(field(page, 'X')).toHaveValue('998');
    take();
    await expect.poll(() => state.saves.length).toBe(1);
    await expect(page.getByText('Saved', { exact: true })).toBeVisible();
    await expect(page.getByTestId('slate-dirty')).toBeVisible();
    await expect(field(page, 'X')).toHaveValue('998');
    await page.getByTestId('slate-save').click();
    await expect(page.getByTestId('slate-dirty')).toHaveCount(0);
    expect(state.saves).toHaveLength(2);
  });

  test('deleting the slate that is open says nothing failed', async ({
    page,
  }) => {
    const state = await open(page);
    const asked: string[] = [];
    page.on('request', (request) => {
      if (request.url().endsWith('/slates/3')) asked.push(request.method());
    });
    const listed = page.waitForResponse(
      (response) => new URL(response.url()).pathname === BASE && state.gone,
    );
    await page.getByTestId('slate-menu').click();
    await page.getByRole('menuitem', { name: 'Delete' }).click();
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Delete' })
      .click();
    await expect(page.locator('[data-edit-block="a"]')).toHaveCount(0);
    await listed;
    // Deleted, and not asked for again.
    expect(asked).toEqual(['DELETE']);
  });
});

/** Three paired screens in the hall, two of them on slate 3. */
const HALL: Venue = {
  version: 1,
  plan: {
    groups: [
      {
        id: 'hall',
        name: '',
        item: { kind: 'shot', shot: { scene: 'slate', params: { slate: 3 } } },
      },
    ],
  },
  screens: [null, null, { kind: 'program' } as const].map((item, i) => ({
    id: i + 1,
    name: `Projector ${i + 1}`,
    group: 'hall',
    item,
    code: null,
    paired_at_ms: 0,
    seen_at_ms: 0,
    report: null,
    agent: null,
    key_id: null,
    key_waiting: false,
  })),
};

test.describe('slate editor and what surrounds it', () => {
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'laid out at laptop width',
  );

  test('a link out asks before it drops unsaved changes', async ({ page }) => {
    await open(page);
    await page.getByLabel('Slate name').fill('Welcome back');
    const nav = page.getByRole('navigation', { name: 'Studio', exact: true });
    await nav.getByRole('link', { name: 'Broadcast setup' }).click();
    const leave = page.getByTestId('slate-leave');
    await leave.getByRole('button', { name: 'Keep editing' }).click();
    await expect(page).toHaveURL(/\/slates$/);
    await expect(page.getByLabel('Slate name')).toHaveValue('Welcome back');

    await nav.getByRole('link', { name: 'Broadcast setup' }).click();
    await leave.getByRole('button', { name: 'Discard' }).click();
    await expect(page).toHaveURL(/\/studio\/setup$/);
  });

  test('a kit’s unsaved changes stay while another view is open', async ({
    page,
  }) => {
    await open(page);
    await page.locator('[data-view="kit"]').click();
    await page.locator('[data-colour="accent"] input').last().fill('#ff8800');
    await expect(page.getByTestId('kit-dirty')).toBeVisible();
    await page.locator('[data-view="slates"]').click();
    await expect(page.locator('[data-edit-block="a"]')).toBeVisible();
    await expect(page.getByTestId('kit-panel')).toBeHidden();
    await page.locator('[data-view="kit"]').click();
    await expect(
      page.locator('[data-colour="accent"] input').last(),
    ).toHaveValue('#ff8800');
    await expect(page.getByTestId('kit-dirty')).toBeVisible();
  });

  test('says how many venue screens a save or a delete changes', async ({
    page,
  }) => {
    const state = new FakeSlates();
    state.venue = HALL;
    await open(page, state);
    await expect(page.getByTestId('slate-on-screens')).toContainText(
      'Shown on 2 venue screens',
    );
    await page.getByTestId('slate-menu').click();
    await page.getByRole('menuitem', { name: 'Delete slate' }).click();
    await expect(page.getByTestId('slate-delete-screens')).toContainText(
      'It is on 2 venue screens',
    );
  });

  test('narrower than the rail of slates, its menu lists them', async ({
    page,
  }) => {
    await open(page);
    await page.setViewportSize({ width: 800, height: 1000 });
    await expect(page.getByTestId('slate-rail')).toBeHidden();
    await page.getByTestId('slate-menu').click();
    await expect(
      page.getByRole('menuitemradio', { name: 'Welcome' }),
    ).toBeChecked();
  });
});

test.describe('slate editor on a tablet', () => {
  test.use({ hasTouch: true });
  test.skip(
    ({ browserName }) => browserName !== 'chromium',
    'touch is driven through Chromium',
  );

  test('a finger moves a block and resizes it by a handle', async ({
    page,
  }) => {
    await open(page);
    const cdp = await page.context().newCDPSession(page);
    const swipe = async (
      from: { x: number; y: number },
      to: { x: number; y: number },
    ) => {
      await cdp.send('Input.dispatchTouchEvent', {
        type: 'touchStart',
        touchPoints: [from],
      });
      for (let i = 1; i <= 8; i++) {
        await cdp.send('Input.dispatchTouchEvent', {
          type: 'touchMove',
          touchPoints: [
            {
              x: from.x + ((to.x - from.x) * i) / 8,
              y: from.y + ((to.y - from.y) * i) / 8,
            },
          ],
        });
      }
      await cdp.send('Input.dispatchTouchEvent', {
        type: 'touchEnd',
        touchPoints: [],
      });
    };
    const s = await scale(page);
    const box = (await page.locator('[data-edit-block="a"]').boundingBox())!;
    const centre = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    await swipe(centre, { x: centre.x + 160 * s, y: centre.y + 80 * s });
    await expect(field(page, 'X')).toHaveValue('360');
    await expect(field(page, 'Y')).toHaveValue('280');

    const handle = (await page
      .locator('[data-handle="end-end"]')
      .boundingBox())!;
    const grip = {
      x: handle.x + handle.width / 2,
      y: handle.y + handle.height / 2,
    };
    await swipe(grip, { x: grip.x + 96 * s, y: grip.y + 40 * s });
    await expect(field(page, 'W')).toHaveValue('496');
    await expect(field(page, 'H')).toHaveValue('136');
  });
});

/** A slate with every kind of block, bound to the kit where it can be. */
function everything(): FakeSlates['slate']['slate'] {
  const typeset = (role: string, colour = 'paper', align = 'start') => ({
    role,
    align,
    weight: 'bold',
    colour,
  });
  return {
    theme: 'default',
    background: { source: 'kit', fit: 'cover' },
    blocks: [
      {
        id: 'logo',
        x: 96,
        y: 64,
        w: 240,
        h: 120,
        kind: 'image',
        props: { asset: 'kit:logo', fit: 'contain' },
      },
      {
        id: 'a',
        x: 96,
        y: 232,
        w: 1100,
        h: 64,
        kind: 'text',
        props: { text: 'World Finals 2026', ...typeset('kicker', 'accent') },
      },
      {
        id: 'title',
        x: 96,
        y: 304,
        w: 1100,
        h: 200,
        kind: 'title',
        props: typeset('display'),
      },
      {
        id: 'clock',
        x: 96,
        y: 528,
        w: 520,
        h: 120,
        kind: 'clock',
        props: { mode: 'to_end', ...typeset('title', 'secondary') },
      },
      {
        id: 'stats',
        x: 96,
        y: 680,
        w: 800,
        h: 140,
        kind: 'stats',
        props: {
          items: ['teams', 'problems', 'length'],
          ...typeset('title', 'paper'),
        },
      },
      {
        id: 'qr',
        x: 1584,
        y: 64,
        w: 240,
        h: 240,
        kind: 'qr',
        props: { url: 'https://example.org/finals' },
      },
      {
        id: 'live',
        x: 1264,
        y: 360,
        w: 560,
        h: 448,
        kind: 'live',
        props: { feed: 'top' },
      },
      {
        id: 'sponsors',
        x: 96,
        y: 872,
        w: 1728,
        h: 144,
        kind: 'sponsors',
        props: { layout: 'strip' },
      },
    ],
  };
}

const FULL_KIT = {
  logo: LOGO_HASH,
  background: BG_HASH,
  sponsors: [
    { asset: DARK_HASH, luma: 0.12 },
    { asset: LIGHT_HASH, luma: 0.93 },
    { asset: LOGO_HASH, luma: 0.8 },
  ],
  accent: '#e0b44c',
  tone: 'dark',
};

/** The colour text in block `id` is drawn in. */
const inkOf = (page: Page, id: string) =>
  page
    .locator(`[data-testid="slate-canvas"] [data-block="${id}"] .bc-slate-text`)
    .evaluate((el) => getComputedStyle(el).color);

test.describe('brand kit', () => {
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'laid out at laptop width',
  );

  test('slates draw the kit: its pictures, sponsors on plates and its accent', async ({
    page,
  }) => {
    const state = new FakeSlates();
    state.slate.slate = everything();
    state.kit = { version: 1, kit: FULL_KIT };
    await open(page, state);
    const canvas = page.getByTestId('slate-canvas');
    await expect(canvas.locator('.bc-slate-bg')).toBeVisible();
    await expect(canvas.locator('[data-block="logo"] img')).toBeVisible();
    await expect(canvas.locator('.bc-slate-sponsor')).toHaveCount(3);
    // The dark logo sits on a plate on the dark frame; the light ones not.
    await expect(
      canvas.locator('.bc-slate-plate[data-plate="dark"]'),
    ).toHaveCount(1);
    expect(await inkOf(page, 'a')).toBe('rgb(224, 180, 76)');
    // The length reads in hours, never as a second clock, its unit set
    // apart from the number.
    const length = canvas
      .locator('[data-block="stats"] .bc-slate-figure')
      .nth(2);
    await expect(length.locator('b')).toHaveText('5');
    await expect(length.locator('.bc-slate-figure-unit')).toHaveText('h');
  });

  for (const [seconds, shown] of [
    [7, LIGHT_HASH],
    [11, DARK_HASH],
  ] as const) {
    test(`a rotating sponsors block shows one logo at a time, each for its own ${seconds} s`, async ({
      page,
    }) => {
      const state = new FakeSlates();
      const slate = everything();
      for (const block of slate.blocks) {
        if (block.kind === 'sponsors') {
          block.props = { layout: 'rotate', seconds };
        }
      }
      state.slate.slate = slate;
      state.kit = { version: 1, kit: FULL_KIT };
      await open(page, state);
      const canvas = page.getByTestId('slate-canvas');
      const logos = canvas.locator(
        '.bc-slate-sponsors[data-layout="rotate"] .bc-slate-sponsor',
      );
      await expect(logos).toHaveCount(1);
      // The server clock picks the logo: turn floor(now / seconds) of three.
      await expect(logos).toHaveAttribute('data-sponsor', shown);
      await page.locator('[data-edit-block="sponsors"]').click();
      await expect(
        page.getByTestId('inspector-block').getByLabel('Each logo for'),
      ).toHaveValue(String(seconds));
    });
  }

  test('the live top block draws flat rows, the board’s top three ranked in the accent', async ({
    page,
  }, info) => {
    const state = new FakeSlates();
    state.slate.slate = everything();
    await open(page, state);
    const rows = page.getByTestId('slate-canvas').locator('.bc-slate-live li');
    await expect(rows).toHaveCount(6);
    await expect(rows.locator('xpath=self::*[@data-top]')).toHaveCount(3);
    const look = await rows.first().evaluate((el) => {
      const style = getComputedStyle(el);
      return { border: style.borderBottomWidth, ground: style.backgroundColor };
    });
    expect(look).toEqual({ border: '0px', ground: 'rgb(36, 28, 61)' });
    await page.getByTestId('slate-canvas').screenshot({
      path: info.outputPath('live-top.png'),
    });
  });

  test('an accent too faint for text is flagged, and text in it shows in paper', async ({
    page,
  }) => {
    const state = new FakeSlates();
    state.slate.slate = everything();
    state.kit = { version: 1, kit: FULL_KIT };
    await open(page, state);
    await page.locator('[data-view="kit"]').click();
    const accent = page.locator('[data-colour="accent"]');
    await expect(accent.locator('[data-contrast="pass"]')).toBeVisible();
    await accent.locator('input:not([type="color"])').fill('#1a1f2b');
    await expect(accent.locator('[data-contrast="fail"]')).toBeVisible();
    // The preview draws the draft: the kicker falls back to paper.
    await expect
      .poll(() =>
        page
          .locator(
            '[data-testid="kit-preview"] [data-block="a"] .bc-slate-text',
          )
          .evaluate((el) => getComputedStyle(el).color),
      )
      .toBe('rgb(244, 241, 251)');
    await page.getByTestId('kit-save').click();
    await expect(page.getByTestId('kit-dirty')).toHaveCount(0);
    expect(state.kitSaves.at(-1)).toMatchObject({ accent: '#1a1f2b' });
  });

  test('saving the kit while a slate is on air asks first', async ({
    page,
  }) => {
    const state = new FakeSlates();
    state.kit = { version: 1, kit: FULL_KIT };
    state.program = 'slate';
    await open(page, state);
    await page.locator('[data-view="kit"]').click();
    await page
      .locator('[data-colour="accent"] input:not([type="color"])')
      .fill('#c0392b');
    await page.getByTestId('kit-save').click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('changes what is on air now');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(page.getByTestId('kit-dirty')).toBeVisible();
    expect(state.kitSaves).toHaveLength(0);

    await page.getByTestId('kit-save').click();
    await dialog.getByRole('button', { name: 'Save anyway' }).click();
    await expect(page.getByTestId('kit-dirty')).toHaveCount(0);
    expect(state.kitSaves.at(-1)).toMatchObject({ accent: '#c0392b' });
  });

  test('a kit edit made while a save is under way is kept, unsaved', async ({
    page,
  }) => {
    const state = new FakeSlates();
    state.kit = { version: 1, kit: FULL_KIT };
    let take = () => {};
    state.held = new Promise((resolve) => (take = resolve));
    await open(page, state);
    await page.locator('[data-view="kit"]').click();
    const accent = page.locator(
      '[data-colour="accent"] input:not([type="color"])',
    );
    await accent.fill('#c0392b');
    await page.getByTestId('kit-save').click();
    await accent.fill('#2b39c0');
    take();
    await expect.poll(() => state.kitSaves.length).toBe(1);
    await expect(page.getByText('Logos and colours saved.')).toBeVisible();
    await expect(accent).toHaveValue('#2b39c0');
    await expect(page.getByTestId('kit-dirty')).toBeVisible();
    await page.getByTestId('kit-save').click();
    await expect(page.getByTestId('kit-dirty')).toHaveCount(0);
    expect(state.kitSaves.at(-1)).toMatchObject({ accent: '#2b39c0' });
  });

  test('a picture uploads from the field it is for, by picker or by drop, and a failure says why there', async ({
    page,
  }) => {
    const state = new FakeSlates();
    await open(page, state);
    await page.locator('[data-view="kit"]').click();
    const logo = page.getByTestId('kit-slot-logo');
    await logo.locator('input[type="file"]').setInputFiles({
      name: 'crest.png',
      mimeType: 'image/png',
      buffer: Buffer.from(PICTURES[LOGO_HASH]!),
    });
    // The picture uploaded here is the one picked here.
    await expect(
      logo.getByRole('radio', { name: 'crest.png' }),
    ).toHaveAttribute('aria-checked', 'true');

    // Several sponsor logos dropped from the desktop at once.
    const sponsors = page.getByTestId('kit-add-sponsor');
    await sponsors.evaluate((el) => {
      const files = new DataTransfer();
      for (const name of ['initech.png', 'umbrella.png']) {
        files.items.add(
          new File([new Uint8Array(8)], name, { type: 'image/png' }),
        );
      }
      for (const type of ['dragenter', 'dragover', 'drop']) {
        el.dispatchEvent(
          new DragEvent(type, {
            dataTransfer: files,
            bubbles: true,
            cancelable: true,
          }),
        );
      }
    });
    await expect(
      page.locator('[data-testid="kit-sponsors"] [data-sponsor]'),
    ).toHaveCount(2);

    // A file of the wrong kind, then a refused upload: each says why, in place.
    await logo.locator('input[type="file"]').setInputFiles({
      name: 'crest.svg',
      mimeType: 'image/svg+xml',
      buffer: Buffer.from('<svg/>'),
    });
    const status = logo.getByTestId('upload-status');
    await expect(status.locator('[data-upload="failed"]')).toContainText(
      'Not a PNG, JPEG or WebP picture.',
    );
    state.refuseUploads = true;
    await logo.locator('input[type="file"]').setInputFiles({
      name: 'huge.png',
      mimeType: 'image/png',
      buffer: Buffer.from(PICTURES[LOGO_HASH]!),
    });
    await expect(status.locator('[data-upload="failed"]')).toHaveCount(2);
    await expect(status).toContainText('huge.png');
    await status.getByRole('button', { name: 'Dismiss' }).first().click();
    await expect(status.locator('[data-upload="failed"]')).toHaveCount(1);
  });

  test('sponsor logos are added with a plate where needed and dragged into order', async ({
    page,
  }) => {
    const state = new FakeSlates();
    await open(page, state);
    await page.locator('[data-view="kit"]').click();
    const picker = page.getByRole('radiogroup', { name: 'Add a logo' });
    await picker.getByRole('radio', { name: 'acme-dark.png' }).click();
    await expect(page.locator(`[data-sponsor="${DARK_HASH}"]`)).toBeVisible();
    await picker.getByRole('radio', { name: 'globex-white.png' }).click();
    const rows = page.locator('[data-testid="kit-sponsors"] [data-sponsor]');
    await expect(rows).toHaveCount(2);
    // Both are cut out: the dark one would vanish on the dark frame, so it
    // sits on a plate; the light one shows on the frame as it is.
    await expect(rows.nth(0)).toContainText('On a plate');
    await expect(rows.nth(1)).not.toContainText('On a');

    // The second dragged above the first.
    const grip = (await page
      .locator(`[data-grip="${LIGHT_HASH}"]`)
      .boundingBox())!;
    const first = (await rows.nth(0).boundingBox())!;
    await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
    await page.mouse.down();
    await page.mouse.move(grip.x + grip.width / 2, first.y + 2, { steps: 6 });
    await page.mouse.up();
    await expect(rows.nth(0)).toHaveAttribute('data-sponsor', LIGHT_HASH);

    await page.getByTestId('kit-save').click();
    await expect(page.getByTestId('kit-dirty')).toHaveCount(0);
    const saved = state.kitSaves.at(-1) as {
      sponsors: { asset: string; luma: number }[];
    };
    expect(saved.sponsors.map((s) => s.asset)).toEqual([LIGHT_HASH, DARK_HASH]);
    expect(saved.sponsors[1]!.luma).toBeLessThan(0.35);
    expect(saved.sponsors[0]!.luma).toBeGreaterThan(0.75);
  });

  test('a picture a slate or the kit uses can not be deleted', async ({
    page,
  }) => {
    const state = new FakeSlates();
    state.slate.slate = {
      ...state.slate.slate,
      background: { source: 'asset', asset: BG_HASH, fit: 'cover' },
    };
    state.kit = { version: 1, kit: { ...FULL_KIT, sponsors: [] } };
    await open(page, state);
    await page.locator('[data-view="pictures"]').click();
    const row = (h: string) => page.locator(`[data-picture="${h}"]`);
    await expect(row(BG_HASH)).toContainText('Used by Welcome');
    await expect(row(LOGO_HASH)).toContainText('the logo');
    await expect(row(BG_HASH).locator('[data-delete]')).toBeDisabled();
    await expect(row(LOGO_HASH).locator('[data-delete]')).toBeDisabled();
    await expect(row(DARK_HASH)).toContainText('Not used');
    await row(DARK_HASH).locator('[data-delete]').click();
    await page.getByRole('button', { name: 'Delete picture' }).last().click();
    await expect(row(DARK_HASH)).toHaveCount(0);
    expect(state.deleted).toEqual([DARK_HASH]);
  });
});

test.describe('slate editor layout', () => {
  test.skip(
    ({ viewport }) => (viewport?.width ?? 0) < 1000,
    'laid out at laptop width',
  );

  test('the safe area shows on demand and layers drag into a new order', async ({
    page,
  }) => {
    await open(page);
    await expect(page.locator('[data-safe-area]')).toHaveCount(0);
    await page.getByTestId('slate-safe-area').click();
    await expect(page.locator('[data-safe-area]')).toBeVisible();

    // Layers list the top block first: b above a. Drag a to the top.
    const rows = page.locator('[data-testid="slate-layers"] [data-layer]');
    await expect(rows.nth(0)).toHaveAttribute('data-layer', 'b');
    const grip = (await page.locator('[data-grip="a"]').boundingBox())!;
    const first = (await rows.nth(0).boundingBox())!;
    await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
    await page.mouse.down();
    await page.mouse.move(grip.x + grip.width / 2, first.y + 2, { steps: 6 });
    await page.mouse.up();
    await expect(rows.nth(0)).toHaveAttribute('data-layer', 'a');
    await page.keyboard.press('Control+z');
    await expect(rows.nth(0)).toHaveAttribute('data-layer', 'b');
  });

  test('the audio check is silent in the editor and says where it plays', async ({
    page,
  }) => {
    await page.addInitScript(() => {
      const made: AudioContext[] = [];
      const Real = window.AudioContext;
      window.AudioContext = class extends Real {
        constructor(options?: AudioContextOptions) {
          super(options);
          made.push(this);
        }
      };
      (window as unknown as { contexts: AudioContext[] }).contexts = made;
    });
    const state = new FakeSlates();
    state.slate.slate = {
      theme: 'default',
      background: { source: 'theme', fit: 'cover' },
      blocks: [
        {
          id: 'a',
          x: 96,
          y: 320,
          w: 1728,
          h: 688,
          kind: 'pattern',
          props: { pattern: 'tone' },
        },
      ],
    };
    await open(page, state);
    const canvas = page.getByTestId('slate-canvas');
    await expect(canvas.locator('.bc-pattern-tone .note')).toHaveText(
      'Silent here. The tone plays on the program overlay only.',
    );
    expect(
      await page.evaluate(
        () =>
          (window as unknown as { contexts: AudioContext[] }).contexts.length,
      ),
    ).toBe(0);
  });

  test('a floor map is laid out by room, rows, columns and aisles, or by a pasted grid', async ({
    page,
  }, info) => {
    const state = new FakeSlates();
    state.floor = floor(200);
    state.slate.slate = {
      theme: 'default',
      background: { source: 'theme', fit: 'cover' },
      blocks: [
        {
          id: 'a',
          x: 96,
          y: 96,
          w: 1728,
          h: 888,
          kind: 'floor',
          props: { room: '', rows: 0, cols: 0, aisles: [], grid: '' },
        },
      ],
    };
    await open(page, state);
    const canvas = page.getByTestId('slate-canvas');
    await expect(canvas.locator('.bc-floor .room')).toHaveCount(3);
    await page.locator('[data-edit-block="a"]').click();
    const inspector = page.getByTestId('inspector-block');
    await inspector.getByRole('combobox', { name: 'Room' }).click();
    await page.getByRole('option', { name: 'Hall B' }).click();
    await expect(canvas.locator('.bc-floor .room')).toHaveCount(1);
    await inspector.getByLabel('Columns', { exact: true }).fill('12');
    await inspector.getByLabel('Aisles after columns').fill('4, 8');
    await inspector.getByLabel('Aisles after columns').blur();
    await expect(canvas.locator('.bc-floor .seat')).toHaveCount(96);
    await page.screenshot({ path: info.outputPath('floor-inspector.png') });
    await inspector
      .getByLabel('Or paste the room from a spreadsheet')
      .fill('lab-b01\tlab-b02\t\tlab-b03\nlab-b04\t\t\tlab-b05');
    await expect(canvas.locator('.bc-floor .seat')).toHaveCount(5);
    // A pasted grid places every seat: rows and columns step aside.
    await expect(inspector.getByLabel('Columns', { exact: true })).toHaveCount(
      0,
    );
  });

  test("a floor map offers the contest's delivery feed by its own name, and places the desk", async ({
    page,
  }, info) => {
    const state = new FakeSlates();
    state.floor = floor(200);
    state.slate.slate = {
      theme: 'default',
      background: { source: 'theme', fit: 'cover' },
      blocks: [
        {
          id: 'a',
          x: 96,
          y: 96,
          w: 1728,
          h: 888,
          kind: 'floor',
          props: { room: 'Hall B', rows: 0, cols: 0, aisles: [], grid: '' },
        },
      ],
    };
    // A contest with no feed says so, and offers nothing to turn on.
    await open(page, state);
    await page.locator('[data-edit-block="a"]').click();
    const inspector = page.getByTestId('inspector-block');
    await expect(inspector.locator('[data-note="no-deliveries"]')).toHaveText(
      'This contest has no delivery feed.',
    );
    await expect(
      inspector.getByRole('combobox', { name: 'Deliveries on the map' }),
    ).toHaveCount(0);

    state.feeds = [
      {
        plugin_id: 'venue-desk',
        kind: 'deliveries',
        path: '/api/plugins/venue-desk/contests/1/deliveries',
        label: 'venue-desk.feed.deliveries',
      },
    ];
    await page.reload();
    await page.locator('[data-edit-block="a"]').click();
    const choice = inspector.getByRole('combobox', {
      name: 'Deliveries on the map',
    });
    await expect(choice).toHaveText('Off');
    await choice.click();
    await page.getByRole('option', { name: 'Balloons' }).click();
    // The closing list hands focus back to its field once it has gone; a
    // number typed before then would lose focus mid-edit.
    await expect(choice).toBeFocused();
    // A number field takes its value on Enter or on leaving it.
    await inspector.getByLabel('Desk row').fill('1');
    await inspector.getByLabel('Desk row').press('Enter');
    await inspector.getByLabel('Desk column').fill('1');
    await inspector.getByLabel('Desk column').press('Enter');
    const canvas = page.getByTestId('slate-canvas');
    await expect(canvas.locator('.bc-floor .desk')).toHaveText('Desk');
    // The desk takes the first cell; Hall B's 96 teams all keep a seat.
    await expect(canvas.locator('.bc-floor .seat')).toHaveCount(96);
    await page.screenshot({
      path: info.outputPath('floor-deliveries-inspector.png'),
    });
  });

  for (const locale of ['en', 'zh-CN']) {
    test(`a line's Shown choice is in view as soon as the line is picked, on a 1280 screen (${locale})`, async ({
      page,
    }, info) => {
      const state = new FakeSlates();
      state.slate.slate = {
        theme: 'default',
        background: { source: 'theme', fit: 'cover' },
        blocks: [
          text(
            'a',
            96,
            96,
            'Starting soon\nThe contest starts at nine\nFollow along here',
          ),
        ],
      };
      await open(page, state, locale);
      await page.setViewportSize({ width: 1280, height: 800 });
      await page.locator('[data-edit-block="a"]').click();
      const shown = page.getByTestId('inspector-block').getByRole('combobox', {
        name: locale === 'en' ? 'Shown' : '显示时段',
      });
      await expect(shown).toBeInViewport({ ratio: 1 });
      await page.screenshot({ path: info.outputPath('shown.png') });
    });
  }

  test('resize handles sit outside the block', async ({ page }) => {
    await open(page);
    await page.locator('[data-edit-block="a"]').click();
    const block = (await page.locator('[data-edit-block="a"]').boundingBox())!;
    const corner = (await page
      .locator('[data-handle="start-start"]')
      .boundingBox())!;
    expect(corner.x + corner.width).toBeLessThanOrEqual(block.x);
    expect(corner.y + corner.height).toBeLessThanOrEqual(block.y);
  });
});

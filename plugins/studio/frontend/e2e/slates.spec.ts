import {
  expect,
  mockApi,
  type Page,
  test,
} from '../../../../packages/web/e2e/api';
import { board, FEED } from './data';

// The slate editor: blocks dragged on the real renderer, snapping to each
// other with guides, undone and redone, and a refused save that keeps the
// editor's copy.

const KEY = 'bk_slates_e2e';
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

/** The contest's slates as the mocked server keeps them. */
class FakeSlates {
  saves: { version: number; slate: unknown }[] = [];
  /** Someone else saves first: the next save is refused. */
  theirs = false;
  slate = {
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
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.addInitScript((lang) => {
    if (lang !== 'en') localStorage.setItem('broccoli-locale', lang);
  }, locale);
  await mockApi(page, 'admin', {
    plugins: ['studio'],
    pluginRoutes: [
      ['GET', at(`${FEED}/board`), () => board(false)],
      [
        'POST',
        /^\/contests\/1\/broadcast-keys$/,
        () => ({ key: KEY, broadcast_key: { id: 9, label: 'console' } }),
      ],
      ['GET', /^\/contests\/1\/broadcast-assets$/, () => ({ assets: [] })],
    ],
  });
  const summary = () => ({
    id: state.slate.id,
    name: state.slate.name,
    version: state.slate.version,
    changed_at_ms: 0,
    changed_by: 'admin',
    pictures: [],
  });
  await page.route(new RegExp(`${BASE}$`), (route) =>
    route.fulfill({ json: { slates: [summary()], max: 100 } }),
  );
  await page.route(new RegExp(`${BASE}/3(\\?.*)?$`), (route, request) => {
    if (request.method() === 'PUT') {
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

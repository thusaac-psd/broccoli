import {
  expect,
  mockApi,
  type Page,
  test,
} from '../../../../../packages/web/e2e/api';
import {
  freeze,
  type Limits,
  type Marks,
  Reel,
} from '../../../../../packages/web/e2e/frames/capture';
import { CLIMBER, HOPPER, resolver } from './board';

// The results presentation's reels for the frame checker
// (`scripts/frame-check`): a final's board pressed through its foot, a
// short climb, the longest climb, and the board after, every frame of it at
// 60 fps with the page's own timers stepped alongside.

const PAGE = '/contests/1/results-presentation';
const DATA = resolver();

export const MARKS: Marks = {
  screen: '[role="application"]',
  sheet: ['.icpc-cut.in .icpc-sheet', '.icpc-sheet'],
  overlays: '.icpc-cursor, .icpc-line',
  particles: '.icpc-confetti-flake',
  row: '.icpc-row',
  flying: '.flying',
  lifted: '.lifted',
  name: '.icpc-team',
  cell: '.icpc-cell',
  flourishes: [
    {
      group: '.icpc-award-layer',
      kind: 'award',
      parts: ':scope, .icpc-award-card',
      animations: ['icpc-award', 'icpc-award-out', 'icpc-dim-in'],
    },
  ],
};

async function open(page: Page) {
  await page.clock.install();
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/resolver$/,
        () => DATA,
      ],
    ],
  });
  await page.goto(PAGE);
  await page.getByRole('button', { name: 'Present on this screen' }).click();
  await expect(
    page.getByRole('application', { name: 'Results presentation' }),
  ).toBeVisible();
  await page.clock.pauseAt(Date.parse('2026-06-01T10:00:01Z'));
  await page.mouse.move(5, 5);
  // The presenter's controls step aside once the pointer rests.
  await page.clock.runFor(3000);
}

/** The row height the board settled on, which the limits scale with. */
async function limits(page: Page): Promise<Limits> {
  const rowPx = await page
    .locator('.icpc-row')
    .first()
    .evaluate((el) => (el as HTMLElement).offsetHeight);
  return {
    rowPx,
    maxFramePx: rowPx / 2,
    stepMs: 300,
    stepEase: [0.3, 0, 0.7, 1],
    swapRiseEm: 0.5,
    swapMs: 300,
    swapEase: [0.4, 0, 0.2, 1],
  };
}

async function press(
  reel: Reel,
  page: Page,
  label: string,
  key = 'ArrowRight',
) {
  reel.mark(label);
  await page.keyboard.press(key);
  await reel.until();
}

async function jumpTo(page: Page, name: string) {
  await page.keyboard.press('j');
  const jump = page.getByRole('dialog', { name: 'Jump to team' });
  await jump.getByRole('textbox').fill(name);
  await jump.getByRole('button', { name: new RegExp(name) }).click();
  await expect(jump).toHaveCount(0);
}

async function reel(page: Page, name: string, style?: string) {
  await open(page);
  await freeze(page);
  if (style) await page.addStyleTag({ content: style });
  return new Reel(page, name, MARKS, await limits(page), true);
}

test('the foot of the board, a short climb and the longest', async ({
  page,
}) => {
  const r = await reel(page, 'resolver-climbs');
  r.mark('load');
  await r.until();
  for (let i = 0; i < 6; i++)
    await press(r, page, `press ${i + 1} at the foot`);
  await jumpTo(page, HOPPER);
  r.mark('jump to a short climb');
  await r.until();
  await press(r, page, 'open its frozen cell');
  await press(r, page, 'a short climb');
  await press(r, page, 'on from the short climb');
  await jumpTo(page, CLIMBER);
  r.mark('jump to the longest climb');
  await r.until();
  await press(r, page, 'open its frozen cell');
  await press(r, page, 'the longest climb');
  await press(r, page, 'on from the longest climb');
  await press(r, page, 'and on');
});

test('the end of the show: the champion and the final standings', async ({
  page,
}) => {
  const r = await reel(page, 'resolver-end');
  await page.keyboard.press('j');
  const jump = page.getByRole('dialog', { name: 'Jump to team' });
  await jump.getByRole('textbox').fill('Team 001');
  await jump.getByRole('button', { name: /Team 001/ }).click();
  r.mark('load at the champion');
  await r.until();
  for (let i = 0; i < 4; i++) await press(r, page, `press ${i + 1} to the end`);
});

// Seeded controls: each plays one part of a short climb in a single frame,
// which the checker must catch.
const ONE_FRAME = 'steps(1, start)';

async function shortClimb(r: Reel, page: Page) {
  await jumpTo(page, HOPPER);
  r.mark('jump to a short climb');
  await r.until();
  await press(r, page, 'open its frozen cell');
  await press(r, page, 'a short climb');
}

test('control: the climb in one frame', async ({ page }) => {
  // Every flight the board plays lands in its first frame.
  await page.addInitScript((easing) => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (keyframes, options) {
      return animate.call(this, keyframes, {
        ...(options as KeyframeAnimationOptions),
        easing,
      });
    };
  }, ONE_FRAME);
  await shortClimb(await reel(page, 'control-resolver-flight'), page);
});

test('control: figures changing in one frame', async ({ page }) => {
  await shortClimb(
    await reel(
      page,
      'control-resolver-figures',
      `.icpc-stage .swap > .face { animation-timing-function: ${ONE_FRAME} !important; }`,
    ),
    page,
  );
});

test('control: the climb eased', async ({ page }) => {
  await shortClimb(await reel(page, 'control-resolver-eased'), page);
});

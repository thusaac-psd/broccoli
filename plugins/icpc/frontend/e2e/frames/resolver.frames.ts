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
/** The team that climbs to 12th just before the climber climbs to 3rd. */
const OPENER = 'Team 153 University';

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
      // A cut: the board a jump or a step back lands on dissolves in over
      // the one it leaves.
      group: '.icpc-cut',
      kind: 'award',
      parts: ':scope',
      ownAnimations: ['icpc-fade-in', 'icpc-fade-out'],
    },
    {
      group: '.icpc-award-layer',
      kind: 'award',
      parts: ':scope, .icpc-award-card',
      animations: ['icpc-award', 'icpc-award-out', 'icpc-dim-in'],
    },
  ],
};

/** Medal counts set before the show, by tier. */
type MedalCounts = Partial<Record<'Gold' | 'Silver' | 'Bronze', number>>;

async function open(page: Page, data = DATA, medals: MedalCounts = {}) {
  await page.clock.install();
  await mockApi(page, 'admin', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/resolver$/,
        () => data,
      ],
    ],
  });
  await page.goto(PAGE);
  for (const [tier, count] of Object.entries(medals)) {
    await page.getByRole('spinbutton', { name: tier }).fill(String(count));
  }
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

async function reel(
  page: Page,
  name: string,
  style?: string,
  data = DATA,
  medals: MedalCounts = {},
) {
  await open(page, data, medals);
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

/** A press `frames` frames after the last, while rows may still fly. */
async function pressIn(
  reel: Reel,
  page: Page,
  frames: number,
  label: string,
  key = 'ArrowRight',
) {
  await reel.run(frames);
  reel.mark(label);
  await page.keyboard.press(key);
}

async function faster(page: Page, times: number) {
  for (let i = 0; i < times; i++) await page.keyboard.press('+');
}

test('presses that land while rows still fly', async ({ page }) => {
  const r = await reel(page, 'resolver-presses-in-flight');
  // A long climb, then the climber's own result and climb pressed while
  // the first is still in the air.
  await jumpTo(page, OPENER);
  r.mark('jump to the climb before the longest');
  await r.until();
  await press(r, page, 'open its frozen cell');
  r.mark('a long climb');
  await page.keyboard.press('ArrowRight');
  await pressIn(r, page, 40, 'the next press in the middle of the climb');
  await pressIn(r, page, 12, 'and the climb after it, fast');
  await r.until();
  // Three fast presses at the foot: one climb, then the next team's result
  // and its climb over rows still stepping aside.
  await jumpTo(page, HOPPER);
  r.mark('jump to the foot');
  await r.until();
  await press(r, page, 'open its frozen cell');
  r.mark('a short climb');
  await page.keyboard.press('ArrowRight');
  await pressIn(r, page, 8, 'fast press 1');
  await pressIn(r, page, 8, 'fast press 2');
  await pressIn(r, page, 8, 'fast press 3');
  await r.until();
});

test('auto-play at the top speed', async ({ page }) => {
  const r = await reel(page, 'resolver-autoplay-top');
  await faster(page, 3);
  await jumpTo(page, HOPPER);
  r.mark('jump to the foot');
  await r.until();
  r.mark('play at 4x');
  await page.keyboard.press('p');
  await r.run(420);
  r.mark('stop');
  await page.keyboard.press('p');
  await r.until();
});

test('a step back and a jump in the middle of a climb', async ({ page }) => {
  const r = await reel(page, 'resolver-back-mid-climb');
  await jumpTo(page, CLIMBER);
  r.mark('jump to the longest climb');
  await r.until();
  await press(r, page, 'open its frozen cell');
  r.mark('the longest climb');
  await page.keyboard.press('ArrowRight');
  await pressIn(r, page, 40, 'back in the middle of it', 'ArrowLeft');
  await r.until();
  await press(r, page, 'the longest climb again');
  await r.run(40);
  r.mark('jump away in the middle of it');
  await jumpTo(page, HOPPER);
  await r.until();
});

for (const [name, times] of [
  ['2x', 1],
  ['top', 3],
] as const) {
  test(`the longest climb at ${name} speed`, async ({ page }) => {
    const r = await reel(page, `resolver-longest-${name}`);
    await faster(page, times);
    await jumpTo(page, CLIMBER);
    r.mark('jump to the longest climb');
    await r.until();
    await press(r, page, 'open its frozen cell');
    await press(r, page, `the longest climb at ${name} speed`);
  });
}

test('a medal line moving and one leaving', async ({ page }) => {
  // Two teams share fourth: with four golds and one silver the gold line
  // moves down a place and nobody wins silver.
  const r = await reel(page, 'resolver-lines', undefined, resolver(true), {
    Gold: 4,
    Silver: 1,
    Bronze: 4,
  });
  await jumpTo(page, 'Team 046 University');
  r.mark('jump to 7th');
  await r.until();
  for (let i = 0; i < 9; i++) await press(r, page, `press ${i + 1} to 4th`);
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

/** Two climbs at the foot, the second pressed while the first flies. */
async function climbOverClimb(r: Reel, page: Page) {
  await jumpTo(page, HOPPER);
  r.mark('jump to a short climb');
  await r.until();
  await press(r, page, 'open its frozen cell');
  r.mark('a short climb');
  await page.keyboard.press('ArrowRight');
  await pressIn(r, page, 8, 'the next team');
  await pressIn(r, page, 8, 'its climb over rows still flying');
  await r.until();
}

test('control: a press that drops the flights still in the air', async ({
  page,
}) => {
  // A flight played again from where it was is dropped, so a row still in
  // the air shows where its next flight starts at once.
  await page.addInitScript(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (keyframes, options) {
      const again =
        Array.isArray(keyframes) &&
        keyframes.length > 0 &&
        'computedOffset' in keyframes[0]!;
      return animate.call(this, again ? [] : keyframes, options);
    };
  });
  await climbOverClimb(await reel(page, 'control-resolver-handover'), page);
});

test('control: a press over flights still in the air, eased', async ({
  page,
}) => {
  await climbOverClimb(
    await reel(page, 'control-resolver-handover-eased'),
    page,
  );
});

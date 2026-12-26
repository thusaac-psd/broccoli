import {
  expect,
  mockApi,
  NOW,
  type Page,
  runClockUntil,
  test,
} from '../../../../packages/web/e2e/api';
import { listedPage } from '../../../../packages/web/e2e/listed';
import type { StandingsView } from '../src/contract.gen';

// A refresh that changes the order moves the rows to their new places. Every
// move is held as it starts and stepped by hand, so what a row passes does
// not hang on how fast the machine draws.

/** A board of the teams `order` names, best first. */
const board = (order: number[]) =>
  ({
    phase: 'during',
    live: true,
    frozen: false,
    frozen_since_ms: null,
    revealed: false,
    can_reveal: false,
    contestants_frozen_since_ms: null,
    tries_shown: false,
    penalty_minutes: 20,
    problem_labels: ['A', 'B'],
    problems: null,
    full_board: true,
    problem_stats: null,
    rows: order.map((id, i) => ({
      rank: i + 1,
      user_id: id + 100,
      username: `team${id}`,
      display_name: `Team ${id}`,
      solved: 2,
      penalty: i,
      problems: {},
    })),
  }) satisfies StandingsView;

const teams = (count: number) => Array.from({ length: count }, (_, i) => i + 1);

/** Opens the board; the function returned serves another order and refreshes. */
async function openBoard(page: Page, first: number[]) {
  let order = first;
  await page.addInitScript(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...args) {
      const animation = animate.apply(this, args);
      animation.pause();
      return animation;
    };
  });
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant', {
    plugins: ['icpc'],
    contestType: 'icpc',
    pluginRoutes: [
      [
        'GET',
        /^\/p\/icpc\/api\/plugins\/icpc\/contests\/1\/standings$/,
        (url) => listedPage(board(order), url),
      ],
    ],
  });
  await page.goto('/contests/1/rankings');
  await expect(row(page, first[0])).toBeVisible();
  return async (next: number[], arrives = next[0]) => {
    order = next;
    await runClockUntil(page, async () =>
      expect((await teamsShown(page)).indexOf(arrives)).toBe(
        next.indexOf(arrives),
      ),
    );
  };
}

const row = (page: Page, team: number) =>
  page.locator(`tr[data-team="${team + 100}"]`);

/** The teams on the page, in the table's order. */
const teamsShown = (page: Page) =>
  page
    .locator('tr[data-team]')
    .evaluateAll((all) =>
      all.map((el) => Number((el as HTMLElement).dataset.team) - 100),
    );

/** Moves every row's move on to `ms` after it started. */
const moveTo = (page: Page, ms: number) =>
  page.evaluate((time) => {
    document.querySelectorAll('tr[data-team]').forEach((el) => {
      for (const animation of el.getAnimations()) animation.currentTime = time;
    });
  }, ms);

/** The teams whose rows are in motion, in the table's order. */
const teamsMoving = (page: Page) =>
  page
    .locator('tr[data-team]')
    .evaluateAll((all) =>
      all
        .filter((el) =>
          el.getAnimations().some((a) => !(a instanceof CSSTransition)),
        )
        .map((el) => Number((el as HTMLElement).dataset.team) - 100),
    );

/** How long the longest move takes; 0 when no row moves. */
const movesMs = (page: Page) =>
  page.evaluate(() =>
    Math.max(
      0,
      ...Array.from(document.querySelectorAll('tr[data-team]')).flatMap((el) =>
        el
          .getAnimations()
          .map((animation) =>
            Number(animation.effect!.getComputedTiming().endTime),
          ),
      ),
    ),
  );

/** Where each team shows, in rows from the top of the board: whole places but
    for the medal rows, which are a little taller. */
const placesShown = (page: Page) =>
  page.locator('tr[data-team]').evaluateAll((all) => {
    const height = all[0].getBoundingClientRect().height;
    const top = all[0].closest('table')!.getBoundingClientRect().top;
    const start = (all[0] as HTMLElement).offsetTop;
    return Object.fromEntries(
      all.map((el) => [
        Number((el as HTMLElement).dataset.team) - 100,
        (el.getBoundingClientRect().top - top - start) / height,
      ]),
    );
  });

test('a team climbing far passes every place in between', async ({ page }) => {
  const refresh = await openBoard(page, teams(12));
  await refresh([12, ...teams(11)]);

  const ms = await movesMs(page);
  // Short: the board is read while it moves.
  expect(ms).toBeGreaterThan(300);
  expect(ms).toBeLessThan(1_500);

  await moveTo(page, 0);
  const start = await placesShown(page);
  for (const team of teams(12)) expect(start[team]).toBeCloseTo(team - 1, 0);

  let last = start;
  const passed = new Set<number>();
  for (let step = 1; step <= 60; step += 1) {
    await moveTo(page, (ms * step) / 60);
    const now = await placesShown(page);
    expect(now[12]).toBeLessThanOrEqual(last[12] + 0.01);
    for (const team of teams(12)) {
      expect(Math.abs(now[team] - last[team])).toBeLessThan(1);
    }
    passed.add(Math.round(now[12]));
    last = now;
  }
  for (const place of teams(11)) expect(passed).toContain(place - 1);
  expect(last[12]).toBeCloseTo(0, 1);
  for (const team of teams(11)) expect(last[team]).toBeCloseTo(team, 0);
});

test('a refresh in the middle of a move carries on from where rows show', async ({
  page,
}) => {
  const refresh = await openBoard(page, teams(12));
  await refresh([12, ...teams(11)]);
  await moveTo(page, (await movesMs(page)) / 2);
  const before = await placesShown(page);
  expect(before[12]).toBeGreaterThan(1);
  expect(before[12]).toBeLessThan(10);

  // Team 11 takes the first place while team 12 is still on its way.
  await refresh([11, 12, ...teams(10)]);
  await moveTo(page, 0);
  const after = await placesShown(page);
  for (const team of teams(12)) {
    expect(after[team], `team ${team}`).toBeCloseTo(before[team], 1);
  }
  await moveTo(page, await movesMs(page));
  const end = await placesShown(page);
  expect(end[11]).toBeCloseTo(0, 1);
  expect(end[12]).toBeCloseTo(1, 1);
});

test('rows that grew since the last refresh stay put when others move', async ({
  page,
}) => {
  const refresh = await openBoard(page, teams(12));
  await page.evaluate(
    () =>
      new Promise<void>((done) => {
        document.documentElement.style.fontSize = '20px';
        // Observers hear of a size in the order they were made: the page's
        // own has by the time this one does.
        new ResizeObserver((_, observer) => {
          observer.disconnect();
          done();
        }).observe(document.querySelector('table')!);
      }),
  );
  await refresh([...teams(10), 12, 11], 12);
  expect(await teamsMoving(page)).toEqual([12, 11]);
});

test('a team climbing onto the page comes in from below it', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 4_000 });
  const refresh = await openBoard(page, teams(60));
  await refresh([55, ...teams(54), ...teams(60).slice(55)]);
  await moveTo(page, 0);
  const edges = (team: number) =>
    row(page, team).evaluate((el) => {
      const { top, bottom } = el.getBoundingClientRect();
      return { top, bottom };
    });
  const [climber, last] = [await edges(55), await edges(49)];
  expect(climber.top).toBeGreaterThanOrEqual(last.bottom - 2);
  // Clipped there: the board grows nothing to scroll for it.
  const region = page.getByRole('region', { name: 'Scoreboard' });
  expect(
    await region.evaluate(
      (el) => el.scrollHeight - el.querySelector('table')!.offsetHeight,
    ),
  ).toBeLessThanOrEqual(1);
  await moveTo(page, await movesMs(page));
  expect((await placesShown(page))[55]).toBeCloseTo(0, 1);
});

test('a viewer climbing onto the page takes the pinned row with them, and no row jumps', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 4_000 });
  // The signed-in contestant is user 2, on the second page.
  const viewer = -98;
  const others = teams(60);
  const refresh = await openBoard(page, [...others, viewer]);
  await expect(page.locator('tbody tr')).toHaveCount(51);
  // A heavier line parts the pinned row from the page.
  await expect(
    page.locator('tbody tr').first().locator('td').first(),
  ).toHaveCSS('border-bottom-width', '2px');
  const topOf = (team: number) =>
    row(page, team).evaluate((el) => el.getBoundingClientRect().top);
  const [first, last] = [await topOf(1), await topOf(49)];

  await refresh([1, viewer, ...others.slice(1)], viewer);
  await expect(page.locator('tbody tr')).toHaveCount(50);
  await moveTo(page, 0);
  expect(Math.abs((await topOf(1)) - first)).toBeLessThan(2);
  expect(Math.abs((await topOf(49)) - last)).toBeLessThan(2);
});

test('the first load, another page and a search draw rows in place', async ({
  page,
}) => {
  await openBoard(page, teams(60));
  expect(await movesMs(page)).toBe(0);

  await page.getByRole('button', { name: /next/i }).click();
  await expect(row(page, 51)).toBeVisible();
  expect(await movesMs(page)).toBe(0);

  await page.getByRole('searchbox').fill('Team 5');
  await runClockUntil(page, async () =>
    expect(await teamsShown(page)).toEqual([5, ...teams(59).slice(49)]),
  );
  expect(await movesMs(page)).toBe(0);
});

test('a viewer who asks for less motion sees rows change place at once', async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const refresh = await openBoard(page, teams(12));
  await refresh([12, ...teams(11)]);
  expect(await movesMs(page)).toBe(0);
  expect((await placesShown(page))[12]).toBeCloseTo(0, 1);
});

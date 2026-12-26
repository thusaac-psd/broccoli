import {
  expect,
  mockApi,
  type MockRoute,
  test,
} from '../../../../packages/web/e2e/api';
import type { Board, ColorsSet } from '../src/contract.gen';
import { PROBLEMS, serving, VENUE } from './venue';

const PAGE = '/contests/1/balloons';
const CONFIG = /^\/contests\/1\/config\/balloons\/balloons$/;
const COLORS = /\/balloons\/contests\/1\/colors$/;

const saves: MockRoute[] = [
  [
    'PUT',
    CONFIG,
    () => ({
      plugin_id: 'balloons',
      namespace: 'balloons',
      config: { enabled: false },
      config_withheld: false,
      position: 0,
      updated_at: '2026-06-01T10:00:00Z',
    }),
  ],
  ['POST', COLORS, () => ({ problems: PROBLEMS }) satisfies ColorsSet],
];

/** `mockApi`'s options for `board`, answering what Setup saves. */
function setup(board: () => Board) {
  const options = serving();
  return {
    ...options,
    pluginRoutes: [
      ['GET', /\/balloons\/contests\/1\/board$/, board] as MockRoute,
      ...saves,
      ...options.pluginRoutes!,
    ],
  };
}

test('a hold nobody set is not saved with the switch', async ({ page }) => {
  const settings = { enabled: true, hold_last_minutes: 60, hold_saved: false };
  await mockApi(
    page,
    'admin',
    setup(() => ({ ...VENUE.board, settings })),
  );
  await page.goto(PAGE);
  await page.getByRole('tab', { name: 'Setup' }).click();
  const saved = () =>
    page.waitForRequest(
      (r) =>
        r.method() === 'PUT' && r.url().endsWith('/config/balloons/balloons'),
    );
  const save = page.getByRole('button', { name: 'Save', exact: true });
  await page.getByRole('switch', { name: 'Use balloons' }).click();
  const first = saved();
  await save.click();
  expect((await first).postDataJSON().config).toEqual({ enabled: false });

  await page.getByLabel('Hold balloons in the last').fill('30');
  const second = saved();
  await save.click();
  expect((await second).postDataJSON().config).toMatchObject({
    hold_last_minutes: 30,
  });
});

test('a board read that is behind the save changes neither the page nor the next save', async ({
  page,
}) => {
  // Every read answers what stood before the save, as a server that has not
  // heard of it yet does.
  const settings = { enabled: true, hold_last_minutes: 60, hold_saved: false };
  let reads = 0;
  await mockApi(
    page,
    'admin',
    setup(() => {
      reads += 1;
      return { ...VENUE.board, settings };
    }),
  );
  await page.goto(PAGE);
  await page.getByRole('tab', { name: 'Setup' }).click();
  const saved = () =>
    page.waitForRequest(
      (r) =>
        r.method() === 'PUT' && r.url().endsWith('/config/balloons/balloons'),
    );
  const save = page.getByRole('button', { name: 'Save', exact: true });
  const use = page.getByRole('switch', { name: 'Use balloons' });
  const hold = page.getByLabel('Hold balloons in the last');
  await use.click();
  await hold.fill('30');
  const before = reads;
  const first = saved();
  await save.click();
  await first;
  await expect.poll(() => reads).toBeGreaterThan(before);
  await expect(save).toBeDisabled();
  await expect(use).not.toBeChecked();
  await expect(hold).toHaveValue('30');

  await use.click();
  const second = saved();
  await save.click();
  expect((await second).postDataJSON().config).toEqual({
    enabled: true,
    hold_last_minutes: 30,
  });
});

test('saving colors sends only the problems changed here, over what others saved', async ({
  page,
}) => {
  let problems = PROBLEMS.map((p) => ({ ...p, color: null as string | null }));
  await mockApi(
    page,
    'admin',
    setup(() => ({ ...VENUE.board, problems })),
  );
  await page.goto(PAGE);
  await page.getByRole('tab', { name: 'Setup' }).click();
  await page.getByRole('button', { name: 'Color of problem A' }).click();
  await page.getByRole('button', { name: 'Red', exact: true }).click();
  // Someone else colors B; the next poll shows it here.
  problems = problems.map((p) =>
    p.problem_id === 2 ? { ...p, color: '#1e88e5' } : p,
  );
  await page.clock.runFor(5_000);
  await expect(
    page.getByRole('img', { name: 'Problem B, Blue' }).first(),
  ).toBeVisible();
  const sent = page.waitForRequest(/\/contests\/1\/colors$/);
  await page.getByRole('button', { name: 'Save colors' }).click();
  expect((await sent).postDataJSON()).toEqual({
    colors: [{ problem_id: 1, color: '#e53935', color_name: '' }],
  });
});

test('past the palette the missing colors are picked by hand', async ({
  page,
}) => {
  const problems = Array.from({ length: 17 }, (_, i) => ({
    ...PROBLEMS[0]!,
    problem_id: i + 1,
    label: `P${i + 1}`,
    color: null,
  }));
  await mockApi(
    page,
    'admin',
    setup(() => ({ ...VENUE.board, problems })),
  );
  await page.goto(PAGE);
  await page.getByRole('tab', { name: 'Setup' }).click();
  await page.getByRole('button', { name: 'Fill 17 missing colors' }).click();
  await expect(
    page.getByRole('button', { name: 'Fill 2 missing colors' }),
  ).toBeDisabled();
  await expect(page.getByText('Pick 2 colors by hand')).toBeVisible();
});

test('Setup names the teams with a seat but no room', async ({ page }) => {
  await mockApi(page, 'admin', serving());
  await page.goto(PAGE);
  await page.getByRole('tab', { name: 'Setup' }).click();
  await expect(
    page.getByText('No room, shown in every room: Team 21 and Team 22'),
  ).toBeVisible();
});

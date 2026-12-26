import { expect, mockApi, test } from '../../../../packages/web/e2e/api';
import { serving } from './venue';

const PAGE = '/contests/1/balloons';

test('every tab is in sight, whatever the width', async ({ page }) => {
  await mockApi(page, 'admin', serving());
  await page.goto(PAGE);
  const strip = page.getByRole('tablist');
  await expect(strip.getByRole('tab')).toHaveCount(5);
  await expect(strip.getByRole('tab', { name: 'Fetch back' })).toBeVisible();
  const hidden = await strip.evaluate(
    (list) => list.scrollWidth - list.clientWidth,
  );
  expect(hidden).toBe(0);
  const frame = (await strip.boundingBox())!;
  for (const tab of await strip.getByRole('tab').all()) {
    const box = (await tab.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(frame.x);
    expect(box.x + box.width).toBeLessThanOrEqual(frame.x + frame.width);
    expect(box.y + box.height).toBeLessThanOrEqual(frame.y + frame.height);
  }
});

test('a row shows the whole room and seat, and its checkbox says what it holds', async ({
  page,
}) => {
  await mockApi(page, 'admin', serving());
  await page.goto(PAGE);
  const row = page.getByRole('checkbox', { name: /2F-ROW10-07/ });
  for (const text of ['2F-ROW10-07', 'Computer Centre, Second Floor']) {
    const cut = await row
      .getByText(text, { exact: true })
      .evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(cut, text).toBe(0);
  }
  const label = await row.getAttribute('aria-label');
  expect(label).toContain('Computer Centre, Second Floor');
  expect(label).toContain('Problem A, Green');
  expect(label).toContain('First to solve A');
  expect(label).toContain('Problem B, Brown');
  expect(label).toContain('Already has D');
});

test('a balloon to pick up is named by its color', async ({ page }) => {
  await mockApi(page, 'admin', serving());
  await page.goto(PAGE);
  await page.getByRole('tab', { name: 'Mine' }).click();
  const pickup = page.getByRole('region', { name: 'Pick up' });
  await expect(pickup.getByText('Green', { exact: true })).toBeVisible();
  await expect(pickup.getByText('Brown', { exact: true })).toBeVisible();
});

test('giving a balloon back says so and can be undone', async ({ page }) => {
  await mockApi(page, 'admin', serving());
  await page.goto(PAGE);
  await page.getByRole('tab', { name: 'Mine' }).click();
  const back = page.getByRole('button', { name: /^Give back/ });
  const done = page.getByRole('button', { name: /^Delivered/ });
  const [b, d] = [(await back.boundingBox())!, (await done.boundingBox())!];
  expect(d.x - (b.x + b.width)).toBeGreaterThanOrEqual(12);
  await back.click();
  await expect(page.getByText('2 balloons for A11 back in the')).toBeVisible();
  const claim = page.waitForRequest(/\/contests\/1\/claim$/);
  await page.getByRole('button', { name: 'Undo' }).click();
  expect((await claim).postDataJSON().items).toEqual([
    { user_id: 9, problem_id: 1 },
    { user_id: 9, problem_id: 2 },
  ]);
});

test('the desk names colors, marks first solves and asks before undoing a delivery another runner made', async ({
  page,
}) => {
  await mockApi(page, 'admin', serving());
  await page.goto(PAGE);
  await page.getByRole('tab', { name: 'Desk' }).click();
  const out = page.getByRole('listitem').filter({ hasText: 'A3' });
  await expect(out).toContainText('Green · Ann');
  await expect(
    out.getByRole('img', { name: 'First to solve A' }),
  ).toBeVisible();
  await page.getByRole('button', { name: /^Delivered/ }).click();
  const line = page.getByRole('listitem').filter({ hasText: 'A5' });
  await expect(line).toContainText('Brown · Ann');
  await expect(line.getByRole('img', { name: /^First to/ })).toBeVisible();
  await line.getByRole('button', { name: /^Undo/ }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Undo a delivery Ann made?');
  const undo = page.waitForRequest(/\/contests\/1\/undeliver$/);
  await dialog.getByRole('button', { name: 'Undo' }).click();
  await undo;
});

test('each balloon to fetch back says why, and names a problem the contest dropped', async ({
  page,
}) => {
  await mockApi(page, 'admin', serving());
  await page.goto(PAGE);
  await page.getByRole('tab', { name: 'Fetch back' }).click();
  const rejudged = page.getByRole('listitem').filter({ hasText: 'A4' });
  await expect(rejudged).toContainText('Brown · Solve no longer counts');
  await expect(
    page.getByRole('listitem').filter({ hasText: 'A7' }),
  ).toContainText('Team disqualified');
  const dropped = page.getByRole('listitem').filter({ hasText: 'A6' });
  await expect(dropped).toContainText(
    'Withdrawn Problem · Purple · Problem removed',
  );
});

test('the queue goes by seat once asked, and stays so', async ({ page }) => {
  await mockApi(page, 'admin', serving());
  await page.goto(PAGE);
  const asked = () => page.waitForRequest((r) => r.url().includes('sort=seat'));
  const first = asked();
  await page.getByRole('button', { name: 'By seat' }).click();
  await first;
  const again = asked();
  await page.reload();
  await again;
  await expect(page.getByRole('button', { name: 'By seat' })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
});

test('a remembered room is kept however it is spelled, and one that is gone is named', async ({
  page,
}) => {
  const remember = (room: string) =>
    page.evaluate(
      (r) => localStorage.setItem('balloons.room.1', JSON.stringify(r)),
      room,
    );
  await mockApi(page, 'admin', serving());
  await page.goto(PAGE);
  const picker = page.getByRole('combobox', { name: 'Room' });
  await expect(picker).toContainText('All rooms');
  await remember('hall a ');
  await page.reload();
  await expect(picker).toContainText('Hall A');
  await remember('Gym');
  await page.reload();
  await expect(picker).toContainText('All rooms');
  await expect(page.getByText('Room “Gym” is no longer')).toBeVisible();
  await page.getByRole('button', { name: 'OK' }).click();
  await expect(page.getByText('Room “Gym” is no longer')).toHaveCount(0);
});

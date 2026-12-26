import {
  expect,
  mockApi,
  NOW,
  type Page,
  type Route,
  test,
} from '../../../../packages/web/e2e/api';
import { PRINT_JOB } from './routes';

// A print dialog closes only once its job is queued, cannot be dismissed
// while it is being sent, and never closes or clears on a timer: a dialog
// reopened right after a print keeps what the contestant types.

async function openPrinting(page: Page) {
  await page.clock.install({ time: NOW });
  await mockApi(page, 'contestant', { plugins: ['print'] });
}

const QUEUED = {
  status: 201,
  json: { ok: true, jobs: 1, pages: 2, status: 'pending' },
};

test('a print dialog cannot be dismissed while its job is being sent', async ({
  page,
}) => {
  await openPrinting(page);
  let send: Route | undefined;
  await page.route('**/api/plugins/print/contests/1/jobs', (route) => {
    send = route;
  });
  await page.goto('/contests/1/problems/1?tab=coding');
  await page.getByRole('button', { name: 'Print code' }).click();
  const dialog = page.getByRole('dialog', { name: 'Print code' });
  await dialog.getByLabel('Code').fill('int main() {}');
  await dialog.getByRole('button', { name: 'Print' }).click();
  await expect.poll(() => send !== undefined).toBe(true);

  await page.keyboard.press('Escape');
  await page.clock.runFor(100);
  await expect(dialog.getByLabel('Code')).toHaveValue('int main() {}');

  await send?.fulfill(QUEUED);
  await expect(dialog).toHaveCount(0);
  await expect(page.getByText('Sent to the print queue')).toBeVisible();
  await expect(page.getByText('1 file(s), ~2 page(s)')).toBeVisible();
});

test('a print dialog reopened right after a print keeps what is typed', async ({
  page,
}) => {
  await openPrinting(page);
  await page.route('**/api/plugins/print/contests/1/jobs', (route) =>
    route.fulfill(QUEUED),
  );
  await page.goto('/contests/1/problems/1?tab=coding');
  const dialog = page.getByRole('dialog', { name: 'Print code' });
  await page.getByRole('button', { name: 'Print code' }).click();
  await dialog.getByLabel('Code').fill('int main() {}');
  await dialog.getByRole('button', { name: 'Print' }).click();
  await expect(page.getByText('Sent to the print queue').first()).toBeVisible();
  // Closing it again is harmless: it is closed once the job is queued.
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);

  await page.getByRole('button', { name: 'Print code' }).click();
  await dialog.getByLabel('Code').fill('second draft');
  await page.clock.runFor(5_000);
  await expect(dialog.getByLabel('Code')).toHaveValue('second draft');
});

test('a print the plugin refuses says what the plugin said, not a generic retry hint', async ({
  page,
}) => {
  await openPrinting(page);
  await page.route('**/api/plugins/print/contests/1/jobs', (route) =>
    route.fulfill({
      status: 429,
      json: {
        code: 'print.RATE_LIMITED',
        message: 'Print limit reached (2 jobs per contestant)',
      },
    }),
  );
  await page.goto('/contests/1/problems/1?tab=coding');
  await page.getByRole('button', { name: 'Print code' }).click();
  const dialog = page.getByRole('dialog', { name: 'Print code' });
  await dialog.getByLabel('Code').fill('int main() {}');
  await dialog.getByRole('button', { name: 'Print' }).click();
  await expect(
    dialog.getByText(
      'Could not send print job (Print limit reached (2 jobs per contestant))',
    ),
  ).toBeVisible();
  await expect(dialog.getByText('Too many requests')).toHaveCount(0);
});

test('no Print button shows where the contest has printing off', async ({
  page,
}) => {
  await openPrinting(page);
  let asked = false;
  await page.route('**/api/plugins/print/contests/1/settings', (route) => {
    asked = true;
    return route.fulfill({ json: { enabled: false, allow_arbitrary: false } });
  });
  await page.goto('/contests/1/problems/1?tab=coding');
  await expect.poll(() => asked).toBe(true);
  await page.clock.runFor(100);
  await expect(page.getByRole('button', { name: 'Print code' })).toHaveCount(0);
});

// Chinese Windows saves sources as GBK; a PDF or a program is no source.
test('a file dropped or chosen is read as its author wrote it, or refused', async ({
  page,
}) => {
  await openPrinting(page);
  await page.goto('/contests/1/problems/1?tab=coding');
  await page.getByRole('button', { name: 'Print code' }).click();
  const dialog = page.getByRole('dialog', { name: 'Print code' });
  const code = dialog.getByRole('textbox', { name: 'Code' });
  const input = dialog.locator('input[type=file]');
  const gbk = Buffer.from([0x23, 0x20, 0xd7, 0xee, 0xb6, 0xcc, 0xc2, 0xb7]);
  const solution = { name: 'path.py', mimeType: '', buffer: gbk };

  await input.setInputFiles(solution);
  await expect(code).toHaveValue('# 最短路');
  await expect(dialog.getByLabel('File name')).toHaveValue('path.py');
  await expect(dialog.getByRole('combobox', { name: 'Language' })).toHaveText(
    'Python',
  );

  // Choosing the same file again reads it again.
  await code.fill('');
  await input.setInputFiles(solution);
  await expect(code).toHaveValue('# 最短路');

  const pdf = Buffer.from('%PDF-1.7\n1 0 obj');
  await input.setInputFiles({ name: 'a.pdf', mimeType: '', buffer: pdf });
  await expect(dialog.getByRole('alert')).toContainText(
    'a.pdf is not a text file',
  );
  await expect(code).toHaveValue('# 最短路');

  for (const target of [
    dialog.getByRole('button', { name: 'Drop a file here' }),
    code,
  ]) {
    await code.fill('');
    const dataTransfer = await page.evaluateHandle(() => {
      const data = new DataTransfer();
      data.items.add(new File(['int main() {}'], 'Main.java'));
      return data;
    });
    await target.dispatchEvent('drop', { dataTransfer });
    await expect(code).toHaveValue('int main() {}');
    await expect(dialog.getByRole('alert')).toHaveCount(0);
  }
  await expect(dialog.getByRole('combobox', { name: 'Language' })).toHaveText(
    'Java',
  );
});

test("a contestant's own prints say what failed and how many are ahead", async ({
  page,
}) => {
  await openPrinting(page);
  await page.route('**/api/plugins/print/jobs/mine**', (route) =>
    route.fulfill({
      json: {
        data: [
          { ...PRINT_JOB, id: 3, actions: [], ahead: 4 },
          { ...PRINT_JOB, id: 2, actions: [], status: 'failed' },
        ],
      },
    }),
  );
  await page.goto('/contests/1/problems/1?tab=coding');
  await expect(page.getByText('4 ahead of you')).toBeVisible();
  await expect(
    page.getByText('This may not have printed. Ask a staff member.'),
  ).toBeVisible();
});

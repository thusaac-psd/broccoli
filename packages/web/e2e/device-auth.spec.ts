import { expect, type Page, test } from '@playwright/test';

import { mockApi } from './api';

const boxes = (page: Page) => page.getByLabel(/^Code digit/);

const code = (page: Page) =>
  boxes(page).evaluateAll((inputs) =>
    inputs.map((input) => (input as HTMLInputElement).value || '.').join(''),
  );

// A code is copied whole from the terminal, and whichever box has the focus
// takes it.
test('a device code pastes into any box, and an emptied box clears', async ({
  page,
}) => {
  await mockApi(page, 'admin');
  await page.goto('/auth/device');
  // The contestants' CLI signs in through the browser, never with a code.
  await expect(page.getByText('broccoli-dev login')).toBeVisible();

  await boxes(page).nth(4).focus();
  await boxes(page)
    .nth(4)
    .evaluate((input) => {
      const clipboardData = new DataTransfer();
      clipboardData.setData('text', 'abcd-1234');
      input.dispatchEvent(
        new ClipboardEvent('paste', {
          clipboardData,
          bubbles: true,
          cancelable: true,
        }),
      );
    });
  await expect.poll(() => code(page)).toBe('ABCD1234');

  // What a phone keyboard's delete key does: an input event, no key.
  await boxes(page).nth(2).fill('');
  await expect.poll(() => code(page)).toBe('AB.D1234');
  await expect(page.getByRole('button', { name: 'Continue' })).toBeDisabled();
  await boxes(page).nth(2).pressSequentially('c');
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page.getByText('broccoli-dev login')).toBeVisible();
});

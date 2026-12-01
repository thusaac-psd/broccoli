// What every plugin that gates Submit on the problem page is checked with: it
// reads its state for the problem on screen, so one problem's gate never
// blocks the next problem's Submit.
import { expect, type Page, test } from './api';

export const UNAVAILABLE = {
  status: 503,
  json: { code: 'SERVICE_UNAVAILABLE', message: 'unavailable' },
};

export const submitButton = (page: Page) =>
  page.getByRole('button', { name: 'Submit' });

/**
 * Opens problem 2's coding tab, then problem 1's, where the gate shows
 * `problemOne` and blocks Submit, then goes back two steps to problem 2's:
 * the problem changes under the same coding tab.
 */
export async function backToProblemTwo(page: Page, problemOne: string) {
  test.skip(
    test.info().project.name === 'phone',
    'the problem links are in the collapsed sidebar',
  );
  await page.goto('/contests/1/problems/2?tab=coding');
  await page
    .getByRole('link', { name: /Sum of Two Integers/ })
    .first()
    .click();
  await submitButton(page).first().click();
  await expect(page.getByText(problemOne)).toBeVisible();
  await expect(submitButton(page)).toBeDisabled();
  await page.evaluate(() => history.go(-2));
  await expect(page).toHaveURL(/\/contests\/1\/problems\/2\?tab=coding/);
}

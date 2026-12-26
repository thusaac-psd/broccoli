import AxeBuilder from '@axe-core/playwright';
import { expect, type Page, type TestInfo } from '@playwright/test';

import { mockApi, type MockOptions, type Viewer } from './api';

// A plugin's checks run axe through here: the package that has it installed.
export { AxeBuilder };

/** A page to check: who opens it, where, in which theme, served how. */
export interface PageCase {
  viewer: Viewer;
  path: string;
  theme: string;
  /** What the mock serves besides the core: plugins, a contest type. */
  served?: Pick<MockOptions, 'plugins' | 'contestType' | 'pluginRoutes'>;
}

/** The app's name, which ends every page title. */
export const APP_NAME = 'Broccoli OJ';

async function open(
  page: Page,
  { viewer, path, theme, served = {} }: PageCase,
) {
  const unanswered = await mockApi(page, viewer, served);
  const failures: string[] = [];
  // The live stream refused while live updates are off is a designed
  // answer: the page polls instead.
  const liveOff = (url: string) =>
    /\/api\/v1\/(contests\/\d+\/)?events(\?|$)/.test(url);
  page.on('response', (response) => {
    if (
      response.status() >= 400 &&
      response.url().includes('/api/') &&
      !(response.status() === 503 && liveOff(response.url()))
    ) {
      failures.push(`${response.status()} ${response.url()}`);
    }
  });
  page.on('console', (message) => {
    if (message.type() === 'error' && !liveOff(message.location().url)) {
      failures.push(message.text());
    }
  });
  page.on('pageerror', (error) => failures.push(error.message));
  await page.addInitScript((t) => localStorage.setItem('theme', t), theme);
  await page.goto(path);
  await page.waitForLoadState('networkidle');
  return { unanswered, failures };
}

/**
 * Opens a page and checks it as every page is checked, the core's and a
 * plugin's alike: no WCAG A/AA violation axe can find, a name in the
 * browser tab, the document language of the UI, toggles that say which item
 * they toggle, nothing wider than a phone screen, every API call answered,
 * and no request the server would refuse or error the page logs.
 */
export async function checkPage(page: Page, info: TestInfo, at: PageCase) {
  const { viewer, path } = at;
  const { unanswered, failures } = await open(page, at);

  const { violations } = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa'])
    .analyze();
  // Soft: a failing page reports every problem, not just the first.
  expect
    .soft(
      violations.map((v) => ({
        rule: v.id,
        nodes: v.nodes.map((n) => n.target.join(' ')),
      })),
    )
    .toEqual([]);

  await expect
    .soft(page)
    .toHaveTitle(
      path === '/' && viewer === 'guest'
        ? APP_NAME
        : new RegExp(`. · ${APP_NAME}$`),
    );
  await expect.soft(page.locator('html')).toHaveAttribute('lang', 'en');

  // Toggles in a list say which item they toggle.
  const toggles = (await page.locator('body').ariaSnapshot())
    .split('\n')
    .map((line) => /- (?:switch|checkbox) "(.*)"/.exec(line)?.[1])
    .filter((name) => name !== undefined);
  expect
    .soft(
      toggles.filter((name, i) => toggles.indexOf(name) !== i),
      'toggles that share a name',
    )
    .toEqual([]);

  if (info.project.name === 'phone') {
    const overflow = await page.evaluate(
      () =>
        document.documentElement.scrollWidth -
        document.documentElement.clientWidth,
    );
    expect.soft(overflow, 'page scrolls sideways').toBe(0);
  }

  expect.soft(unanswered, 'API calls the mock does not answer').toEqual([]);
  expect(failures).toEqual([]);
}

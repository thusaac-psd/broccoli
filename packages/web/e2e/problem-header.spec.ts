import { expect, test } from '@playwright/test';

import { mockApi, problem } from './api';
import registries from './fixture-registries.json' with { type: 'json' };

for (const [problem_type, checker_format, badge] of [
  ['checked', 'custom', 'Custom judge'],
  ['relayed', 'custom', null],
  ['unknown', 'custom', null],
  ['checked', 'removed', null],
  ['checked', 'plain', null],
  ['checked', 'blank', null],
] as const) {
  test(`problem header badges for ${problem_type} with ${checker_format}`, async ({
    page,
  }) => {
    await mockApi(page, 'admin', {
      pluginRoutes: [
        [
          'GET',
          /^\/problems\/1$/,
          () => ({ ...problem(1), problem_type, checker_format }),
        ],
        [
          'GET',
          /^\/plugins\/registries$/,
          () => ({
            ...registries,
            problem_types: ['checked', 'relayed'],
            evaluators: [
              {
                ...registries.evaluators[0],
                problem_type: 'checked',
                uses_checker: true,
              },
              {
                ...registries.evaluators[0],
                problem_type: 'relayed',
                uses_checker: false,
              },
            ],
            checker_formats: ['custom', 'plain', 'blank'],
          }),
        ],
      ],
      translations: {
        en: {
          [`identifier.problemType.${problem_type}`]: 'Example type',
          'identifier.checker.custom.badge': 'Custom judge',
          'identifier.checker.removed.badge': 'Removed judge',
          'identifier.checker.blank.badge': '  ',
        },
      },
    });
    const labels = page.locator('h1 + div > span');
    if (badge) {
      // The problem and its translations can arrive before the registries.
      await page.route('**/api/v1/plugins/registries', async (route) => {
        await expect(labels).toHaveText(['Example type', '1000 ms', '256 MB']);
        await route.fallback();
      });
    }
    await page.goto('/problems/1');
    await expect(labels).toHaveText([
      'Example type',
      ...(badge ? [badge] : []),
      '1000 ms',
      '256 MB',
    ]);
  });
}

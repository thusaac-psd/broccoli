import { expect, mockApi, test } from '../../../../packages/web/e2e/api';
import plugin from '../../../../packages/web/e2e/fixture-plugin.json' with { type: 'json' };

// A plugin's own widget for a config field shows the field's title in the
// user's language, as the host's form does: the plugin pack's translation,
// with the schema's text only as the fallback.
test("a plugin's field widget names its field in the user's language", async ({
  page,
}) => {
  await mockApi(page, 'admin', { plugins: ['config-ui-test'] });
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  await page.route('**/api/v1/admin/plugins', (route) =>
    route.fulfill({
      json: [
        {
          ...plugin,
          id: 'config-ui-test',
          name: 'config-ui-test',
          config_schemas: [
            {
              namespace: 'appearance',
              description: 'Visual appearance settings',
              scopes: ['plugin'],
              json_schema: {
                type: 'object',
                properties: {
                  accent_color: {
                    type: 'string',
                    title: 'Accent Color',
                    description: 'CSS color value',
                  },
                },
              },
            },
          ],
        },
      ],
    }),
  );
  await page.route('**/api/v1/admin/plugins/config-ui-test/config', (route) =>
    route.fulfill({ json: [] }),
  );
  await page.goto('/admin/plugins');
  await page.getByRole('button', { name: '配置' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('强调色').first()).toBeVisible();
  await expect(dialog.getByText('CSS 颜色值')).toBeVisible();
  await expect(dialog.getByText('Accent Color')).toHaveCount(0);
});

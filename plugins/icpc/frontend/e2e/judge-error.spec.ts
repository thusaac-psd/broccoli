import {
  expect,
  mockApi,
  SYSTEM_ERROR_DETAIL,
  test,
} from '../../../../packages/web/e2e/api';

test("a judge error a plugin raised shows in the language of that plugin's pack", async ({
  page,
}) => {
  await page.addInitScript(() =>
    localStorage.setItem('broccoli-locale', 'zh-CN'),
  );
  await mockApi(page, 'admin', { plugins: ['icpc'] });
  await page.route(/\/api\/v1\/submissions\/5$/, (route) =>
    route.fulfill({
      json: {
        ...SYSTEM_ERROR_DETAIL,
        result: {
          ...SYSTEM_ERROR_DETAIL.result,
          error_code: 'icpc.NO_TEST_CASES',
          error_message: 'Problem has no test cases; cannot be judged',
        },
      },
    }),
  );
  await page.goto('/submissions/5');
  await expect(
    page.getByText(
      '该题目没有测试点，无法评测。请联系比赛工作人员添加测试点。',
    ),
  ).toBeVisible();
});

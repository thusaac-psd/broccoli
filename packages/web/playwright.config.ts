import { defineConfig, devices } from '@playwright/test';

// Browser checks of the built app (`pnpm build` first), served by Vite's
// preview server with every API call answered by `e2e/api.ts`: no backend,
// no network, the same data and clock on every run. The core's checks live
// in `e2e`, each plugin's beside it in `plugins/<plugin>/frontend/e2e`, found
// by the glob, so a plugin's checks need no edit here.
export default defineConfig({
  testDir: '../..',
  testMatch: [
    'packages/web/e2e/**/*.spec.ts',
    'plugins/*/frontend/e2e/**/*.spec.ts',
  ],
  fullyParallel: true,
  // A hosted CI runner can stall every browser for 15 to 20 seconds: on Dec
  // 12 two first loads of a problem page missed the default 5 s while the
  // check beside them took 16 s to load the home page. A waiting assertion
  // still passes the moment the page shows what it waits for, so only a
  // failing check waits longer. A check that bounds how fast something
  // happens passes its own timeout.
  expect: { timeout: process.env.CI ? 15_000 : 5_000 },
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? 'list' : 'line',
  use: { baseURL: 'http://127.0.0.1:4173', trace: 'off' },
  projects: [
    { name: 'desktop', use: { ...devices['Desktop Chrome'] } },
    {
      name: 'phone',
      use: {
        ...devices['Desktop Chrome'],
        viewport: { width: 390, height: 844 },
      },
    },
  ],
  webServer: {
    command: 'pnpm exec vite preview --host 127.0.0.1 --port 4173 --strictPort',
    url: 'http://127.0.0.1:4173/login',
    reuseExistingServer: !process.env.CI,
  },
});

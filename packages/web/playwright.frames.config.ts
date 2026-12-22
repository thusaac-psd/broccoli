import { defineConfig, devices } from '@playwright/test';

import config from './playwright.config';

// The frame checker's reels (`scripts/frame-check`): each `*.frames.ts`
// steps a page a sixtieth of a second at a time and shoots every frame into
// `FRAMES_DIR`. Run on purpose for a change to motion, never with the
// browser checks: a reel takes minutes and judges nothing itself.
export default defineConfig({
  ...config,
  testMatch: [
    'packages/web/e2e/**/*.frames.ts',
    'plugins/*/frontend/e2e/**/*.frames.ts',
  ],
  fullyParallel: true,
  timeout: 1_800_000,
  projects: [
    {
      name: 'frames',
      use: {
        ...devices['Desktop Chrome'],
        viewport: { width: 1920, height: 1080 },
        deviceScaleFactor: 1,
      },
    },
  ],
});

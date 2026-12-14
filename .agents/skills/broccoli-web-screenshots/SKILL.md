---
name: broccoli-web-screenshots
description:
  Use to drive the Broccoli web app in a real browser with Playwright, run the
  browser checks, and take screenshots of a page to confirm a UI change, against
  the mocked API or a running stack.
---

# Drive the web app and take screenshots

Two targets. The browser checks (`packages/web/e2e`) run the built app against a
mocked API (`e2e/api.ts`), so they need no backend and see the same data on
every run. A screenshot of the real thing needs the running stack
(`broccoli-run-stack`).

## Browser checks (what CI runs)

```bash
pnpm --filter @broccoli/web-sdk build
pnpm build
pnpm --filter @broccoli/web exec playwright install chromium   # once per machine
pnpm --filter @broccoli/web test:e2e                           # desktop and phone
pnpm --filter @broccoli/web test:e2e -- e2e/pages.spec.ts --project=desktop
```

Every API call the app makes needs an answer in `e2e/api.ts`; an unanswered one
fails the test, so a new endpoint the app calls gets a mock there. Pass
`--trace on` to one failing test to record a trace, then
`pnpm --filter @broccoli/web exec playwright show-trace <trace.zip>`.

## A screenshot of a page

Write the script outside the repository and run it from `packages/web`, where
`@playwright/test` resolves. Point `BASE` at the dev server
(`http://localhost:5173`) or at the preview of a build
(`pnpm --filter @broccoli/web preview`, `http://localhost:4173`).

```bash
cat > /tmp/shot.mjs <<'EOF'
import { createRequire } from 'node:module';
// Resolved from the working directory, so the script itself can live anywhere.
const require = createRequire(`${process.cwd()}/`);
const { chromium } = require('@playwright/test');
const [base, path, out] = process.argv.slice(2);
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 });
// Sign in first when the page needs a session.
if (process.env.USER_NAME) {
  await page.goto(`${base}/login`);
  await page.getByLabel(/user ?name/i).fill(process.env.USER_NAME);
  await page.getByLabel(/password/i).fill(process.env.USER_PASSWORD);
  await page.getByRole('button', { name: /sign in|log in/i }).click();
  await page.waitForURL((url) => !url.pathname.startsWith('/login'));
}
await page.goto(`${base}${path}`);
await page.waitForLoadState('networkidle');
await page.screenshot({ path: out, fullPage: true });
await browser.close();
EOF
cd packages/web && USER_NAME=admin USER_PASSWORD=admin-password-123 \
  node /tmp/shot.mjs http://localhost:5173 /admin /tmp/admin.png
```

For a phone, use `devices['Pixel 7']` from `@playwright/test` in `newPage`
instead of the viewport (it sets its own scale). If the machine already has a
Chromium, pass `executablePath` to `chromium.launch` rather than installing
another. Look at the screenshot before you report it: a blank page or an error
boundary is a failure, not a picture.

## Reviewing a page, not only capturing it

When asked whether a page or a whole flow is right, sweep it rather than taking
one picture:

- every role that sees it (contestant, judge, admin, signed out);
- English and Simplified Chinese, at 1280 wide and on a phone; Chinese labels
  are shorter or longer than English and break layouts differently;
- long names (a 40-character team name, a long problem title) and empty, one and
  many rows;
- text that wraps, truncates without a tooltip, or pushes a button off screen.

Report each finding with its screenshot, role, language and viewport.

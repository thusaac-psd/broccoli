// Loads the console and the program overlay once, so vite compiles them
// before the contest starts.
//   node warm.mjs <web> <contest>
import { createRequire } from 'node:module';
const { chromium } = createRequire(import.meta.url)('playwright');
const [web, contest] = process.argv.slice(2);
const browser = await chromium.launch();
const ctx = await browser.newContext({ baseURL: web });
const login = await ctx.request.post('/api/v1/auth/login', { data: { username: 'admin', password: 'admin-password-123' } });
const { id } = await login.json();
await ctx.addInitScript((id) => localStorage.setItem('broccoli_session_user', String(id)), id);
const page = await ctx.newPage();
for (let i = 0; i < 3; i++) {
  await page.goto(`/contests/${contest}/studio`);
  try { await page.getByTestId('auto-cut').waitFor({ timeout: 120000 }); console.log('console ready'); break; } catch { console.log('console not yet', i); }
}
await page.goto(`/screen/contests/${contest}/program`);
await page.waitForTimeout(5000);
await browser.close();

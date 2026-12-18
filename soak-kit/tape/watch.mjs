// Opens the director console and the program overlay, as on the day, and
// logs each change the overlay draws: {t, scene, names, slots}, t in wall
// ms. Team ids come from the overlay's own team slots and names.
//   node watch.mjs <web> <contest> <overlay_key> <out.jsonl> <stop_at_iso>
import { createWriteStream } from 'node:fs';
import { createRequire } from 'node:module';

const { chromium } = createRequire(import.meta.url)('playwright');

const [web, contest, key, out, stopAt] = process.argv.slice(2);
const sink = createWriteStream(out);
const browser = await chromium.launch();

// The console, signed in as the bootstrap admin, open beside the run as
// on the day. It drives nothing: Auto runs on the server. Its renderer's
// memory is logged, and every change of the state its Auto switch shows
// is written to this script's log.
const desk = await browser.newContext({ baseURL: web, viewport: { width: 1920, height: 1080 } });
const login = await desk.request.post('/api/v1/auth/login', {
  data: { username: 'admin', password: 'admin-password-123' },
});
if (!login.ok()) throw new Error(`login: ${login.status()}`);
// The login leaves its refresh cookie in this context, and the session
// hint tells the app to sign in from it.
const { id: userId } = await login.json();
await desk.addInitScript((id) => {
  localStorage.setItem('broccoli_session_user', String(id));
}, userId);
const consolePage = await desk.newPage();
await consolePage.exposeFunction('logAuto', (state) => {
  console.log(`${new Date().toISOString()} console: Auto ${state}`);
});
await consolePage.addInitScript(() => {
  let last = '';
  new MutationObserver(() => {
    const state = document.querySelector('[data-testid="auto-cut-state"]')?.getAttribute('data-state') ?? '';
    if (state && state !== last) {
      last = state;
      window.logAuto(state);
    }
  }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-state'] });
});
await consolePage.goto(`/contests/${contest}/studio`);
await consolePage.getByTestId('auto-cut').waitFor({ timeout: 120_000 }).catch(async (e) => {
  await consolePage.screenshot({ path: `${out}.console-fail.png` });
  throw e;
});
console.log('console: open');

// The program overlay, as OBS opens it.
const obs = await browser.newContext({ baseURL: web, viewport: { width: 1920, height: 1080 } });
const program = await obs.newPage();
await program.exposeFunction('logShot', (shot) => {
  sink.write(`${JSON.stringify({ t: Date.now(), ...shot })}\n`);
});
await program.addInitScript(() => {
  let last = '';
  const look = () => {
    const screen = document.querySelector('.bc-screen');
    if (!screen) return;
    const names = Array.from(
      screen.querySelectorAll('.tc .name, .plate .name, .namebar .name'),
    ).map((el) => el.textContent?.trim() ?? '');
    const slots = Array.from(screen.querySelectorAll('[data-team]')).map((el) =>
      Number(el.getAttribute('data-team')),
    );
    const shot = { scene: screen.getAttribute('data-scene'), names, slots };
    const key = JSON.stringify(shot);
    if (key !== last) {
      last = key;
      window.logShot(shot);
    }
  };
  new MutationObserver(look).observe(document, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ['data-scene', 'data-team'],
    characterData: true,
  });
});
for (const [name, page] of [['console', consolePage], ['program', program]]) {
  page.on('crash', () => console.error(`${name}: crashed`));
  page.on('close', () => console.error(`${name}: closed`));
}
await program.goto(`/screen/contests/${contest}/program#key=${key}`);
console.log('program: open');

const stop = Date.parse(stopAt);
while (Date.now() < stop) {
  await new Promise((done) => setTimeout(done, 10_000));
  if (consolePage.isClosed() || program.isClosed()) throw new Error('a page closed');
}
sink.end();
await browser.close();
console.log('done');

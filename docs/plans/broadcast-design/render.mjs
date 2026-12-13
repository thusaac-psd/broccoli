// Renders the key frames in keyframes.html at 1920x1080, and each one as a
// phone shows it: full screen in landscape (844x390 CSS px at 3x) and inline
// in portrait (390x844 at 3x), the two ways Bilibili's app plays a stream.
//
//   node render.mjs --fonts <node_modules> [--out out]
//
// <node_modules> holds @fontsource/barlow-condensed and
// @fontsource/noto-sans-sc (`npm i @fontsource/barlow-condensed
// @fontsource/noto-sans-sc` in any directory).

import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { mkdir, readFile } from 'node:fs/promises';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');

const args = Object.fromEntries(
  process.argv.slice(2).reduce((pairs, arg, i, all) => {
    if (arg.startsWith('--')) pairs.push([arg.slice(2), all[i + 1]]);
    return pairs;
  }, []),
);
const here = dirname(fileURLToPath(import.meta.url));
const fonts = resolve(args.fonts ?? 'node_modules');
const out = resolve(args.out ?? join(here, 'out'));
const frames = [
  'main',
  'frozen',
  'focus',
  'split',
  'lower-third',
  'first-solve',
  'stats',
  'hold',
];

const faces = [
  ['barlow-condensed', ['400', '600']],
  ['noto-sans-sc', ['400', '600']],
];
async function fontsCss() {
  let css = '';
  for (const [pkg, weights] of faces) {
    for (const w of weights) {
      const text = await readFile(
        join(fonts, '@fontsource', pkg, `${w}.css`),
        'utf8',
      );
      // Overlays never swap faces on air: block until the face is in.
      css += text
        .replaceAll('./files/', `/fs/${pkg}/files/`)
        .replaceAll('font-display: swap', 'font-display: block');
    }
  }
  return css;
}

const types = {
  '.html': 'text/html',
  '.css': 'text/css',
  '.woff2': 'font/woff2',
  '.woff': 'font/woff',
  '.png': 'image/png',
};
const server = createServer(async (req, res) => {
  try {
    const url = new URL(req.url, 'http://x');
    let body;
    if (url.pathname === '/fonts.css') body = await fontsCss();
    else if (url.pathname.startsWith('/fs/'))
      body = await readFile(join(fonts, '@fontsource', url.pathname.slice(4)));
    else if (url.pathname.startsWith('/out/'))
      body = await readFile(join(out, url.pathname.slice(5)));
    else body = await readFile(join(here, url.pathname));
    res.writeHead(200, {
      'content-type':
        types[extname(url.pathname)] ?? 'application/octet-stream',
    });
    res.end(body);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}`;

await mkdir(out, { recursive: true });
const browser = await chromium.launch();
try {
  const page = await browser.newPage({
    viewport: { width: 1920, height: 1080 },
  });
  for (const frame of frames) {
    await page.goto(`${base}/keyframes.html#${frame}`);
    await page.evaluate(async () => {
      await document.fonts.ready;
    });
    await page.screenshot({ path: join(out, `${frame}.png`) });
  }
  for (const [name, width, height] of [
    ['phone-landscape', 844, 390],
    ['phone-portrait', 390, 844],
  ]) {
    const phone = await browser.newPage({
      viewport: { width, height },
      deviceScaleFactor: 3,
    });
    for (const frame of frames) {
      const w = width > height ? Math.round((height * 16) / 9) : width;
      const hgt = Math.round((w * 9) / 16);
      await phone.setContent(
        `<body style="margin:0;background:#000;height:100vh;display:grid;${width > height ? 'place-items:center' : 'align-content:start;padding-top:44px'}">
          <img src="${base}/out/${frame}.png" style="width:${w}px;height:${hgt}px;display:block">
        </body>`,
      );
      await phone.waitForLoadState('networkidle');
      await phone.screenshot({ path: join(out, `${frame}-${name}.png`) });
    }
    await phone.close();
  }
} finally {
  await browser.close();
  server.close();
}
console.log(`rendered ${frames.length} frames to ${out}`);

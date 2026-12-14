// Ships the overlays' two faces with the plugin, so a screen on a closed
// venue network draws them with nothing fetched from the internet: copies the
// 400 and 600 weights of Barlow Condensed and Noto Sans SC from their
// @fontsource packages into dist/fonts and writes dist/fonts.css, which
// plugin.toml lists beside styles.css. A screen waits for its faces before
// it draws (`font-display: block`), so it never swaps a face on air.
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = dirname(dirname(fileURLToPath(import.meta.url)));
const out = join(root, 'dist', 'fonts');
mkdirSync(out, { recursive: true });

const css = [];
for (const face of ['barlow-condensed', 'noto-sans-sc']) {
  const dir = dirname(require.resolve(`@fontsource/${face}/package.json`));
  for (const weight of ['400', '600']) {
    const text = readFileSync(join(dir, `${weight}.css`), 'utf8');
    // Only the woff2 files: every browser a screen runs in reads them.
    for (const [, file] of text.matchAll(/url\(\.\/files\/([^)]+\.woff2)\)/g)) {
      copyFileSync(join(dir, 'files', file), join(out, file));
    }
    css.push(
      text
        .replace(
          /url\(\.\/files\/([^)]+\.woff2)\) format\('woff2'\)(, url\([^)]+\) format\('woff'\))?/g,
          "url(./fonts/$1) format('woff2')",
        )
        .replace(/font-display: swap/g, 'font-display: block')
        // Under names of their own: the app's pages list 'Noto Sans SC' as a
        // system face, and must never download these, or wait for them.
        .replace(/font-family: '([^']+)'/g, "font-family: 'Studio $1'"),
    );
  }
}
writeFileSync(join(root, 'dist', 'fonts.css'), css.join('\n'));

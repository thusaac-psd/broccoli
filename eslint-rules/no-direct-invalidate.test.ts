import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';

import { READS } from '../packages/web/src/lib/reads.ts';

// A page that changed something says what it changed (`useAnnounceChange` in
// @broccoli/web-sdk/live), and every read whose line in the map names that
// change is read again. A page that lists the queries itself misses the ones
// its author did not think of, and every one added later.

const ROOT = join(import.meta.dirname, '..');

/** Where the one call lives, and signing in as someone else, which rereads all. */
const ALLOWED = new Set([
  'packages/web-sdk/src/auth/AuthProvider.tsx',
  'packages/web-sdk/src/live/reads.ts',
  'packages/web-sdk/src/live/use-live.ts',
]);

const DIRECT = /\.invalidateQueries\(/;

test('the web app says what changed, never which queries to read again', () => {
  const found: string[] = [];
  for (const root of ['packages/web/src', 'packages/web-sdk/src']) {
    for (const file of readdirSync(join(ROOT, root), { recursive: true })) {
      const path = join(root, String(file));
      if (!/\.tsx?$/.test(path) || /\.test\.tsx?$/.test(path)) continue;
      if (ALLOWED.has(path)) continue;
      if (DIRECT.test(readFileSync(join(ROOT, path), 'utf8'))) found.push(path);
    }
  }
  assert.deepEqual(
    found,
    [],
    'say what changed with useAnnounceChange, and name that change in the ' +
      'line of each read it changes (packages/web/src/lib/reads.ts)',
  );
});

test('a plugin never names a query of the web app', () => {
  const names = Object.keys(READS).map((name) => name.split('/')[0]);
  const hostKey = new RegExp(
    `queryKey: \\[\\s*'(?:${[...new Set(names)].join('|')})'`,
  );
  const found: string[] = [];
  const plugins = join(ROOT, 'plugins');
  for (const plugin of readdirSync(plugins)) {
    const src = join('plugins', plugin, 'frontend/src');
    if (!existsSync(join(ROOT, src))) continue;
    for (const file of readdirSync(join(ROOT, src), { recursive: true })) {
      const path = join(src, String(file));
      if (!/\.tsx?$/.test(path)) continue;
      if (hostKey.test(readFileSync(join(ROOT, path), 'utf8')))
        found.push(path);
    }
  }
  assert.deepEqual(
    found,
    [],
    'say what changed with useAnnounceChange, or key the read by the plugin',
  );
});

// The web core names no shipped plugin.
//
// The host knows nothing about individual plugins: no source, test, fixture
// or comment in the web app (`packages/web/src`), its build-time plugin
// wiring and scripts (`packages/web/plugins`, `packages/web/scripts`), its
// core browser checks (`packages/web/e2e`) or the web SDK
// (`packages/web-sdk/src`) names a plugin that ships under `plugins/`. A
// plugin's own browser checks live beside it, in
// `plugins/<plugin>/frontend/e2e`, and the core's checks drive the core with
// neutral, made-up plugin ids.
//
// The names come from the plugins themselves: each directory under
// `plugins/` with a `plugin.toml` contributes its directory name and its
// manifest's `name`, in both their `-` and `_` spellings, so a new plugin is
// guarded without editing this test. A name matches as a whole token, in any
// letter case. A name that is also an ordinary word (`WORD_NAMES`) matches
// only where it stands as an identifier: quoted, or a path segment. The
// Rust core's counterpart is
// `packages/repo-guards/tests/core_names_no_plugin.rs`.

import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { test } from 'node:test';

import { parse } from 'smol-toml';

const ROOT = join(import.meta.dirname, '../../..');

/** The trees this guard covers. */
const SCANNED = [
  'packages/web/src',
  'packages/web/plugins',
  'packages/web/scripts',
  'packages/web/e2e',
  'packages/web-sdk/src',
];

/** Plugin names that are also ordinary English words, so prose may use them. */
const WORD_NAMES = ['cooldown', 'print'];

/** Files that name a plugin, each with the reason it must. */
const ALLOWED: Record<string, string> = {
  'packages/web/src/core-names-no-plugin.test.ts':
    'this guard lists the plugin names that are ordinary words',
};

const SOURCE = /\.(ts|tsx|js|mjs|json|css|html)$/;
const SKIPPED_DIRS = new Set([
  'node_modules',
  'dist',
  'build',
  '.react-router',
]);

/** Every shipped plugin's names, lowercased, in both spellings. */
function pluginNames(): Set<string> {
  const names = new Set<string>();
  for (const dir of readdirSync(join(ROOT, 'plugins'))) {
    const manifest = join(ROOT, 'plugins', dir, 'plugin.toml');
    if (!existsSync(manifest)) continue;
    const parsed = parse(readFileSync(manifest, 'utf8'));
    const own = [dir];
    if (typeof parsed.name === 'string') own.push(parsed.name);
    for (const name of own) {
      const lower = name.toLowerCase();
      names.add(lower);
      names.add(lower.replaceAll('-', '_'));
    }
  }
  assert.ok(names.size > 4, `found the shipped plugins: ${[...names]}`);
  return names;
}

/** The source files under `dir`, build output skipped. */
function sources(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    const path = join(dir, entry);
    if (statSync(path).isDirectory()) {
      if (!SKIPPED_DIRS.has(entry)) sources(path, out);
    } else if (SOURCE.test(entry) && !entry.endsWith('.gen.ts')) {
      out.push(path);
    }
  }
  return out;
}

const isTokenChar = (c: string | undefined) => !!c && /[A-Za-z0-9_-]/.test(c);
const isQuoteOrSlash = (c: string | undefined) =>
  c === '"' || c === "'" || c === '`' || c === '/';

/** Whether `line` (lowercased) names `name` as `pluginNames` describes. */
export function lineNames(line: string, name: string): boolean {
  const word = WORD_NAMES.includes(name);
  for (
    let at = line.indexOf(name);
    at !== -1;
    at = line.indexOf(name, at + 1)
  ) {
    const before = line[at - 1];
    const after = line[at + name.length];
    if (
      word
        ? isQuoteOrSlash(before) && isQuoteOrSlash(after)
        : !isTokenChar(before) && !isTokenChar(after)
    ) {
      return true;
    }
  }
  return false;
}

/** Every `path:line: text` in the covered trees that names a plugin. */
function namingLines(): string[] {
  const names = [...pluginNames()];
  const found: string[] = [];
  for (const tree of SCANNED) {
    for (const file of sources(join(ROOT, tree)).sort()) {
      const path = relative(ROOT, file).replaceAll('\\', '/');
      if (path in ALLOWED) continue;
      readFileSync(file, 'utf8')
        .split('\n')
        .forEach((line, index) => {
          const lower = line.toLowerCase();
          const name = names.find((candidate) => lineNames(lower, candidate));
          if (name) {
            found.push(
              `${path}:${index + 1}: names \`${name}\`: ${line.trim()}`,
            );
          }
        });
    }
  }
  return found;
}

test('no web core source names a shipped plugin', () => {
  const found = namingLines();
  assert.deepEqual(
    found,
    [],
    `the web core names shipped plugins; give the test a neutral name or move it into the plugin's own browser checks (plugins/<plugin>/frontend/e2e):\n${found.join('\n')}`,
  );
});

test('every allowed file still needs its exception', () => {
  const names = [...pluginNames()];
  for (const [path, reason] of Object.entries(ALLOWED)) {
    const lower = readFileSync(join(ROOT, path), 'utf8').toLowerCase();
    assert.ok(
      names.some((name) =>
        lower.split('\n').some((line) => lineNames(line, name)),
      ),
      `${path} (${reason}) names no shipped plugin any more; drop it from ALLOWED`,
    );
  }
});

test('a name matches as a whole token, and a word name only as an identifier', () => {
  assert.ok(lineNames('contest_type: "alpha-judge"', 'alpha-judge'));
  assert.ok(lineNames('see plugins/alpha-judge/src', 'alpha-judge'));
  assert.ok(!lineNames('alpha-judge-extra', 'alpha-judge'));
  assert.ok(!lineNames('my_alpha-judge', 'alpha-judge'));
  const word = WORD_NAMES[0];
  assert.ok(!lineNames(`a ${word} of a minute`, word));
  assert.ok(lineNames(`plugin_id: '${word}'`, word));
  assert.ok(lineNames(`/api/v1/p/${word}/route`, word));
});

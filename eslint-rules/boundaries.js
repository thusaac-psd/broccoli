/**
 * Import boundaries between the web app, the web SDK and plugin frontends.
 *
 * - The web app (`packages/web`) never imports a plugin frontend: the host
 *   knows nothing about individual plugins and loads them at run time.
 * - The web SDK (`packages/web-sdk`) never imports the web app or a plugin:
 *   it is what both build against.
 * - A plugin frontend (`plugins/<name>/`) reaches the host only through the
 *   SDK's published subpaths, `@broccoli/web-sdk/<subpath>` (every
 *   `packages/web-sdk/src/<subpath>/index.ts`, the rule `SDK_SHARED_DEPS` in
 *   `packages/web/plugins/shared-deps.ts` and the SDK's `exports` map
 *   follow), since the host's import map resolves exactly those at run
 *   time. A relative import stays inside its own plugin directory.
 * - A plugin's browser checks (`plugins/<name>/frontend/e2e/`) run in
 *   Playwright, not behind the import map, and drive the host through its
 *   browser harness: they may also import `packages/web/e2e/`.
 *
 * Every import form is read: `import`, `export ... from` and `import()`.
 */

import { existsSync, readdirSync } from 'node:fs';
import { dirname, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const SDK_SRC = resolve(ROOT, 'packages/web-sdk/src');

/** The SDK subpaths a plugin may import. */
const SDK_SUBPATHS = new Set([
  'plugin.css',
  ...readdirSync(SDK_SRC, { withFileTypes: true })
    .filter(
      (entry) =>
        entry.isDirectory() &&
        existsSync(resolve(SDK_SRC, entry.name, 'index.ts')),
    )
    .map((entry) => entry.name),
]);

/** `path` relative to the repository root, with `/` separators. */
function fromRoot(path) {
  return relative(ROOT, path).split(sep).join('/');
}

/** The host's browser harness, which a plugin's browser checks drive. */
const HOST_HARNESS = 'packages/web/e2e/';

/** Which side of a boundary a repository path is on. */
function zoneOf(rel) {
  if (rel.startsWith('packages/web/')) return { kind: 'web', rel };
  if (rel.startsWith('packages/web-sdk/')) return { kind: 'sdk', rel };
  const plugin = /^plugins\/([^/]+)\//.exec(rel);
  if (plugin) return { kind: 'plugin', name: plugin[1], rel };
  return { kind: 'other', rel };
}

/** Whether a plugin-zone path is one of that plugin's browser checks. */
function isBrowserCheck(zone) {
  return zone.rel.startsWith(`plugins/${zone.name}/frontend/e2e/`);
}

/** Why importing `spec` from the file at `filename` crosses a boundary. */
export function crossing(filename, spec) {
  const from = zoneOf(fromRoot(filename));
  if (from.kind === 'other') return null;

  if (spec.startsWith('.')) {
    const to = zoneOf(fromRoot(resolve(dirname(filename), spec)));
    if (from.kind === 'plugin') {
      if (to.kind === 'plugin' && to.name === from.name) return null;
      if (isBrowserCheck(from) && to.rel.startsWith(HOST_HARNESS)) return null;
      return 'pluginEscapes';
    }
    if (to.kind === 'plugin') return 'hostImportsPlugin';
    if (from.kind === 'sdk' && to.kind === 'web') return 'sdkImportsWeb';
    return null;
  }

  if (!spec.startsWith('@broccoli/')) return null;
  if (spec.startsWith('@broccoli/plugin-')) {
    return from.kind === 'plugin' ? 'pluginImportsHost' : 'hostImportsPlugin';
  }
  if (
    from.kind === 'sdk' &&
    spec.startsWith('@broccoli/web') &&
    !spec.startsWith('@broccoli/web-sdk')
  ) {
    return 'sdkImportsWeb';
  }
  if (from.kind === 'plugin') {
    const sdk = /^@broccoli\/web-sdk\/([^/]+)$/.exec(spec);
    if (!sdk || !SDK_SUBPATHS.has(sdk[1])) return 'pluginImportsHost';
  }
  return null;
}

function create(context) {
  const filename = context.filename;
  function check(source) {
    if (
      !source ||
      source.type !== 'Literal' ||
      typeof source.value !== 'string'
    ) {
      return;
    }
    const messageId = crossing(filename, source.value);
    if (messageId) {
      context.report({ node: source, messageId, data: { spec: source.value } });
    }
  }
  return {
    ImportDeclaration: (node) => check(node.source),
    ExportNamedDeclaration: (node) => check(node.source),
    ExportAllDeclaration: (node) => check(node.source),
    ImportExpression: (node) => check(node.source),
  };
}

const importBoundary = {
  meta: {
    type: 'problem',
    messages: {
      hostImportsPlugin:
        "'{{spec}}' is a plugin: the host knows nothing about individual plugins and reaches them only through the generic slots, hooks and routes.",
      sdkImportsWeb:
        "'{{spec}}' is the web app: the SDK is what the app and plugins build against, so it never imports either.",
      pluginImportsHost:
        "'{{spec}}' is not a published SDK subpath: a plugin frontend imports the host only as @broccoli/web-sdk/<subpath> (a directory of packages/web-sdk/src with an index.ts).",
      pluginEscapes:
        "'{{spec}}' leaves this plugin's directory: share it through @broccoli/web-sdk instead.",
    },
    schema: [],
  },
  create,
};

export default {
  rules: {
    'import-boundary': importBoundary,
  },
};

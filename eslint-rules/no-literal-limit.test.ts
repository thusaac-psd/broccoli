import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';

// How long a field may be is the server's to say, and the web app reads it
// from `API_LIMITS`. A number written beside the field goes stale the day
// the server's changes: the form then refuses what the server takes, or
// sends what it refuses.

const ROOT = join(import.meta.dirname, '..');

/** A `maxLength` or `max` with its number written in place. */
const LITERAL_LIMIT = /\b(maxLength|max)=\{([\d_]+)\}/g;

/**
 * Numbers that bound a control's own shape, not what the server takes: the
 * characters of a one-character box, a clock's hours and minutes, a percentage.
 */
const OWN_SHAPE = new Set(['1', '2', '23', '59', '100']);

function literalLimits(text: string): string[] {
  return [...text.matchAll(LITERAL_LIMIT)]
    .filter(([, , value]) => !OWN_SHAPE.has(value))
    .map(([found]) => found);
}

test('the guard finds a literal limit and leaves a named one', () => {
  assert.deepEqual(literalLimits('<Input maxLength={256} />'), [
    'maxLength={256}',
  ]);
  assert.deepEqual(literalLimits('max={API_LIMITS.testCaseScoreMax}'), []);
  assert.deepEqual(literalLimits('maxLength={1}'), []);
});

test('the web app takes its limits from the server', () => {
  const found: string[] = [];
  for (const root of ['packages/web/src', 'packages/web-sdk/src']) {
    for (const file of readdirSync(join(ROOT, root), { recursive: true })) {
      const path = join(root, String(file));
      if (!path.endsWith('.tsx')) continue;
      const text = readFileSync(join(ROOT, path), 'utf8');
      for (const limit of literalLimits(text)) found.push(`${path}: ${limit}`);
    }
  }
  assert.deepEqual(
    found,
    [],
    'read the limit from API_LIMITS in @broccoli/web-sdk/api',
  );
});

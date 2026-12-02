import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  batchLabels,
  clashingLabels,
  groupNotes,
  packageMatches,
  packageShelf,
  readiness,
  statementLanguage,
} from './package-import.ts';

test('a package imports the statement asked for, else the UI language, else English', () => {
  assert.equal(statementLanguage(['en', 'ru'], 'ru', 'en'), 'ru');
  assert.equal(statementLanguage(['en', 'zh'], undefined, 'zh-CN'), 'zh');
  assert.equal(statementLanguage(['ru', 'en'], 'de', 'fr'), 'en');
  assert.equal(statementLanguage(['ru', 'uk'], undefined, 'fr'), 'ru');
  assert.equal(statementLanguage([], undefined, 'en'), undefined);
});

test('errors block a package and warnings ask for a look', () => {
  assert.equal(readiness(false, []), 'blocked');
  assert.equal(
    readiness(true, [{ level: 'info' }, { level: 'warning' }]),
    'attention',
  );
  assert.equal(readiness(true, [{ level: 'info' }]), 'clean');
});

test('a batch takes the next free labels and clashes are found', () => {
  assert.deepEqual(batchLabels(new Set(['A', 'C']), 3), ['B', 'D', 'E']);
  assert.deepEqual(
    [...clashingLabels(new Set(['A']), ['A', 'B', 'B ', ''])],
    ['A', 'B'],
  );
});

test('notes of one kind group together, in first-seen order', () => {
  const note = (level: 'error' | 'warning', key: string) => ({ level, key });
  const groups = groupNotes([
    note('error', 'missingFile'),
    note('warning', 'noTimeLimit'),
    note('error', 'missingFile'),
  ]);
  assert.deepEqual(
    groups.map((g) => [g[0].key, g.length]),
    [
      ['missingFile', 2],
      ['noTimeLimit', 1],
    ],
  );
});

test('a long batch sorts into what needs a look, what is ready and what is done', () => {
  const warn = [{ level: 'warning' as const }];
  assert.equal(
    packageShelf({ kind: 'reviewing' }, false, [], false),
    'needsLook',
  );
  assert.equal(
    packageShelf({ kind: 'reviewing' }, true, warn, false),
    'needsLook',
  );
  assert.equal(packageShelf({ kind: 'reviewing' }, true, [], false), 'ready');
  assert.equal(packageShelf({ kind: 'reviewing' }, true, [], true), 'ready');
  assert.equal(
    packageShelf({ kind: 'reviewing' }, false, [], true),
    'needsLook',
  );
  assert.equal(
    packageShelf({ kind: 'unsettled', message: 'x' }, true, [], false),
    'needsLook',
  );
  assert.equal(
    packageShelf({ kind: 'importFailed', message: 'x' }, true, [], false),
    'needsLook',
  );
  assert.equal(
    packageShelf({ kind: 'imported', problemId: 1 }, true, [], false),
    'imported',
  );
  assert.equal(
    packageShelf({ kind: 'uploading' }, undefined, [], false),
    'other',
  );
});

test('a package is found by its title or its file name', () => {
  assert.ok(packageMatches(' sum ', 'Sum of Two', 'a.zip'));
  assert.ok(packageMatches('A.ZIP', undefined, 'a.zip'));
  assert.ok(!packageMatches('xor', 'Sum of Two', 'a.zip'));
  assert.ok(packageMatches('', undefined));
});

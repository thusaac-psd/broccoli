import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  type Change,
  type ChangedIds,
  HOST_CHANGES,
  isChanged,
} from '@broccoli/web-sdk/live';

import { READS } from './reads.ts';

const rereads = (
  key: readonly unknown[],
  change: Change,
  ids?: ChangedIds,
): boolean => isChanged(READS, key, change, ids);

test('every change a page can announce is one some read shows', () => {
  // The SDK's own reads show these; the web app has none that do.
  const sdkOnly = new Set<Change>(['registries', 'submission-visibility']);
  const shown = new Set<Change>(
    Object.values(READS).flatMap((read) =>
      'changedBy' in read ? [...read.changedBy] : [],
    ),
  );
  assert.deepEqual(
    HOST_CHANGES.filter((change) => !shown.has(change) && !sdkOnly.has(change)),
    [],
  );
});

test('a changed account is read again wherever it is listed', () => {
  assert.ok(rereads(['admin-users', 'all'], 'users'));
  assert.ok(rereads(['contest-participants', 3, 'roster'], 'users'));
  assert.ok(rereads(['users', 'picker', ''], 'users'));
});

test('what a contest or problem still lacks follows all it is made of', () => {
  for (const change of [
    'contest-problems',
    'problems',
    'test-cases',
    'attachments',
    'configs',
    'plugins',
  ] as const) {
    assert.ok(rereads(['readiness', 'contest', 3], change), change);
  }
});

test('a deleted contest leaves its own page alone and its lists do not', () => {
  assert.equal(rereads(['contest', 3], 'contest-list'), false);
  assert.ok(rereads(['admin-contests', 'all'], 'contest-list'));
  assert.ok(rereads(['search-index', 1, null], 'contest-list'));
});

test('a contestant who submits reads only their own lists again', () => {
  const sent = { contest: 3, problem: 7 };
  assert.ok(rereads(['contest-submission-languages', 3], 'submissions', sent));
  for (const key of [
    ['contest', 3],
    ['contest-problems', 3, 'viewer'],
    ['problem', 7, 3],
    ['contest-participants', 3],
    ['contest-report', 3],
  ]) {
    assert.equal(rereads(key, 'submissions', sent), false, String(key));
  }
});

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';

import { QueryClient } from '@tanstack/react-query';

import {
  announceChange,
  heardRead,
  HOST_TOPICS,
  isChanged,
  type ReadKey,
  type Reads,
  registerReads,
} from './reads.ts';

const READS = {
  roster: { scope: ['contest'], changedBy: ['participants', 'users'] },
  statement: { scope: ['contest', 'problem'], changedBy: ['problems'] },
  'ops/queue': { changedBy: ['judgements'] },
  'ops/log': { fixed: 'a tail' },
  ops: { changedBy: ['workers'] },
} as const satisfies Reads;

test('a change reads again what names it, and nothing else', () => {
  assert.equal(isChanged(READS, ['roster', 1], 'participants'), true);
  assert.equal(isChanged(READS, ['roster', 1], 'users'), true);
  assert.equal(isChanged(READS, ['roster', 1], 'problems'), false);
  assert.equal(isChanged(READS, ['unheard-of', 1], 'participants'), false);
});

test('a change to one record leaves the reads of another alone', () => {
  const of5 = { contest: 5 };
  assert.equal(isChanged(READS, ['roster', 5, 'x'], 'participants', of5), true);
  assert.equal(isChanged(READS, ['roster', '5'], 'participants', of5), true);
  assert.equal(isChanged(READS, ['roster', 6], 'participants', of5), false);
  assert.equal(
    isChanged(READS, ['statement', 5, 2], 'problems', { problem: 2 }),
    true,
  );
  assert.equal(
    isChanged(READS, ['statement', 5, 3], 'problems', { problem: 2 }),
    false,
  );
});

test('a read or a change that names no record may be of any', () => {
  const change = { problem: 2 };
  assert.equal(
    isChanged(READS, ['statement', null, 2], 'problems', change),
    true,
  );
  assert.equal(isChanged(READS, ['statement', 5], 'problems', change), true);
  assert.equal(isChanged(READS, ['roster', 5], 'users', { user: 9 }), true);
});

test('the longest name a key starts with is its read', () => {
  assert.equal(isChanged(READS, ['ops', 'queue', {}], 'judgements'), true);
  assert.equal(isChanged(READS, ['ops', 'queue', {}], 'workers'), false);
  assert.equal(isChanged(READS, ['ops', 'fleet'], 'workers'), true);
  assert.equal(isChanged(READS, ['ops', 'log'], 'workers'), false);
});

test('a change reaches the reads of the app, the SDK and each plugin', async () => {
  const client = new QueryClient();
  registerReads(client, READS);
  registerReads(client, {
    'demo-board': {
      scope: ['contest'],
      changedBy: ['participants', 'demo.board'],
    },
  });
  const keys = [
    ['roster', 5],
    ['roster', 6],
    ['demo-board', 5],
    ['contest-disqualification', 5, 1],
  ];
  const stale = () =>
    keys.filter((key) => client.getQueryState(key)?.isInvalidated);
  const fill = () => keys.forEach((key) => client.setQueryData(key, 1));

  fill();
  await announceChange(client, 'participants', { contest: 5 });
  assert.deepEqual(stale(), [keys[0], keys[2], keys[3]]);

  fill();
  await announceChange(client, 'demo.board', { contest: 5 });
  assert.deepEqual(stale(), [keys[2]]);
  client.clear();
});

test('only a declared read has a key', () => {
  const keys: ReadKey<typeof READS>[] = [
    ['roster', 1],
    ['ops', 'queue', {}],
    // @ts-expect-error no line of the map says what changes it
    ['rooster', 1],
  ];
  assert.equal(keys.length, 3);
});

test('a live read is heard on its topics and read again with its other pages', () => {
  const client = new QueryClient();
  registerReads(client, {
    rows: { changedBy: ['problems'] },
    'rows/of': {
      scope: ['contest'],
      changedBy: ['problems'],
      heardOn: ['contest'],
    },
  });
  assert.deepEqual(heardRead(client, ['rows', 'of', 5, { page: 2 }]), {
    topics: ['contest'],
    invalidates: ['rows', 'of', 5],
  });
  assert.equal(heardRead(client, ['rows', 'all']), null);
  assert.equal(heardRead(client, ['unheard-of']), null);
});

test('the topics are the ones the server publishes', () => {
  const server = readFileSync(
    join(import.meta.dirname, '../../../server/src/services/live_events.rs'),
    'utf8',
  );
  const topics = /pub mod topics \{([\s\S]*?)\n\}/.exec(server)?.[1] ?? '';
  const published = [...topics.matchAll(/pub const \w+: &str = "([^"]+)"/g)];
  assert.deepEqual(published.map(([, name]) => name).sort(), [...HOST_TOPICS]);
});

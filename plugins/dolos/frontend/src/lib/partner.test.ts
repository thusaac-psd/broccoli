import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Pair } from '../types.ts';
import { ownSide, partnerOf } from './partner.ts';

const pair = {
  left_submission: 10,
  right_submission: 20,
  left_user: 1,
  right_user: 2,
  left_username: 'alice',
  left_display_name: null,
  right_username: 'bob',
  right_display_name: 'Bob',
  left_at: '2026-12-13T05:00:00.000000Z',
  right_at: '2026-12-13T06:00:00.000000Z',
} as Pair;

test('the partner of a pair is the side not asked about, either way round', () => {
  assert.deepEqual(partnerOf(pair, 10), {
    submissionId: 20,
    userId: 2,
    username: 'bob',
    displayName: 'Bob',
    at: '2026-12-13T06:00:00.000000Z',
  });
  assert.equal(partnerOf(pair, 20).submissionId, 10);
  assert.equal(partnerOf(pair, 20).at, '2026-12-13T05:00:00.000000Z');
});

test("a contestant's own side of a pair is the one they submitted", () => {
  assert.equal(ownSide(pair, 2).submissionId, 20);
  assert.equal(ownSide(pair, 1).submissionId, 10);
});

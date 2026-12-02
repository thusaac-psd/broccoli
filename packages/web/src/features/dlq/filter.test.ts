import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  dlqApiFilter,
  picksAllMatching,
  readDlqFilter,
  writeDlqFilter,
} from './filter.ts';

test('an address with no filters reads as the open messages', () => {
  const state = readDlqFilter(new URLSearchParams());
  assert.equal(state.resolved, 'unresolved');
  assert.deepEqual(dlqApiFilter(state), { resolved: false });
  assert.equal(picksAllMatching(dlqApiFilter(state)), false);
});

test('filters round-trip through the address, leaving other parameters', () => {
  const state = {
    type: 'stuck_submission',
    resolved: 'all' as const,
    errorCode: 'PLUGIN_TRAP',
    contestId: '4',
    problemId: '',
    since: '',
    until: '',
  };
  const params = writeDlqFilter(new URLSearchParams('page=3'), state);
  assert.equal(params.get('page'), '3');
  assert.equal(params.has('problem'), false);
  assert.deepEqual(readDlqFilter(params), state);
});

test('the server filter leaves out unset and unreadable fields', () => {
  const filter = dlqApiFilter({
    type: '',
    resolved: 'resolved',
    errorCode: '',
    contestId: 'abc',
    problemId: '12',
    since: '2026-12-01T10:00',
    until: 'not a time',
  });
  assert.equal(filter.resolved, true);
  assert.equal(filter.problem_id, 12);
  assert.equal(filter.contest_id, undefined);
  assert.equal(filter.failed_until, undefined);
  assert.equal(typeof filter.failed_since, 'string');
});

// A bulk action on a filter takes only the open messages it matches, so the
// list offers all its matches only while it shows open messages alone: then
// the count it shows is the count the action takes.
test('all matches are offered only while the list shows open messages', () => {
  const narrowed = { problem_id: 12 };
  assert.equal(picksAllMatching({ ...narrowed, resolved: false }), true);
  assert.equal(picksAllMatching({ ...narrowed, resolved: true }), false);
  assert.equal(picksAllMatching(narrowed), false);
  assert.equal(picksAllMatching({ resolved: false }), false);
});

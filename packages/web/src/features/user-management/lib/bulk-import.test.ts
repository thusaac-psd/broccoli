import assert from 'node:assert/strict';
import test from 'node:test';

import { RequestError } from '@broccoli/web-sdk/api';
import type { CreatedUser } from '@broccoli/web-sdk/auth';

import {
  batchFailure,
  createdUsers,
  type ImportBatch,
  importSucceeded,
  planImport,
  sendImport,
  unsettledBatches,
} from './bulk-import.ts';
import { IMPORT_BATCH_SIZE, type ParsedBulkUser } from './bulk-users.ts';

const roster = (count: number): ParsedBulkUser[] =>
  Array.from({ length: count }, (_, i) => ({
    username: `seat_${i}`,
    display_name: `Seat ${i}`,
  }));

const made = (users: ParsedBulkUser[]): CreatedUser[] =>
  users.map((user, i) => ({
    id: i + 1,
    username: user.username,
    display_name: user.display_name,
    password: `pw_${user.username}`,
    roles: ['contestant'],
    created_at: '2026-01-01T00:00:00Z',
  }));

const kinds = (batches: ImportBatch[]) => batches.map((b) => b.state.kind);

const taken = new RequestError(409, 'USERNAME_TAKEN', 'taken');
const dropped = new TypeError('Failed to fetch');
const serverError = new RequestError(500, 'INTERNAL_ERROR', 'boom');
const timedOut = new RequestError(null, 'NETWORK_ERROR', 'timeout');
const alreadyDone = new RequestError(
  409,
  'IDEMPOTENCY_RESPONSE_NOT_STORED',
  'done',
);
const outcomeUnknown = new RequestError(
  409,
  'IDEMPOTENCY_OUTCOME_UNKNOWN',
  'unknown',
);

test('a refusal is not created; a lost answer may have been', () => {
  assert.equal(batchFailure(taken).kind, 'refused');
  assert.equal(
    batchFailure(new RequestError(400, 'VALIDATION_ERROR')).kind,
    'refused',
  );
  for (const error of [dropped, serverError, timedOut, outcomeUnknown]) {
    assert.equal(batchFailure(error).kind, 'unknown', String(error));
  }
  assert.equal(batchFailure(alreadyDone).kind, 'createdEarlier');
});

test('an import succeeds only when every batch created its users', async () => {
  const users = roster(IMPORT_BATCH_SIZE * 2 + 3);
  const batches = await sendImport(planImport(users), async (batch) =>
    made(batch),
  );
  assert.deepEqual(kinds(batches), ['created', 'created', 'created']);
  assert.equal(importSucceeded(batches), true);
  assert.equal(createdUsers(batches).length, users.length);
  assert.deepEqual(unsettledBatches(batches), []);
});

test('a later batch that fails keeps the earlier credentials and lists the rest', async () => {
  const users = roster(IMPORT_BATCH_SIZE * 3);
  let sent = 0;
  const batches = await sendImport(planImport(users), async (batch) => {
    sent += 1;
    if (sent === 2) throw dropped;
    return made(batch);
  });
  assert.equal(sent, 2, 'the import stops at the batch that failed');
  assert.deepEqual(kinds(batches), ['created', 'unknown', 'notSent']);
  assert.equal(importSucceeded(batches), false);
  assert.equal(createdUsers(batches).length, IMPORT_BATCH_SIZE);
  assert.deepEqual(
    unsettledBatches(batches).map((b) => [b.start, b.users.length]),
    [
      [IMPORT_BATCH_SIZE, IMPORT_BATCH_SIZE],
      [IMPORT_BATCH_SIZE * 2, IMPORT_BATCH_SIZE],
    ],
  );
});

test('a batch created by an earlier attempt is never reported as a success', async () => {
  const batches = await sendImport(planImport(roster(3)), async () => {
    throw alreadyDone;
  });
  assert.deepEqual(kinds(batches), ['createdEarlier']);
  assert.equal(importSucceeded(batches), false);
  assert.deepEqual(unsettledBatches(batches), []);
});

test('a retry sends exactly the batches not created, as they were', async () => {
  const users = roster(IMPORT_BATCH_SIZE * 3);
  let fail = true;
  const first = await sendImport(planImport(users), async (batch) => {
    if (batch[0].username === `seat_${IMPORT_BATCH_SIZE}` && fail) {
      throw serverError;
    }
    return made(batch);
  });
  assert.deepEqual(kinds(first), ['created', 'unknown', 'notSent']);

  fail = false;
  const resent: ParsedBulkUser[][] = [];
  const retried = await sendImport(first, async (batch) => {
    resent.push(batch);
    return made(batch);
  });
  assert.deepEqual(resent, [first[1].users, first[2].users]);
  assert.deepEqual(kinds(retried), ['created', 'created', 'created']);
  assert.equal(importSucceeded(retried), true);
  assert.equal(createdUsers(retried).length, users.length);
});

test('a retry stopped early keeps what is known of the batches it did not reach', async () => {
  const users = roster(IMPORT_BATCH_SIZE * 3);
  const first = await sendImport(planImport(users), async (batch) => {
    if (batch[0].username === 'seat_0') return made(batch);
    throw dropped;
  });
  const retried = await sendImport(first, async () => {
    throw taken;
  });
  assert.deepEqual(kinds(retried), ['created', 'refused', 'notSent']);
});

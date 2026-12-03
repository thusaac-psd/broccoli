import { errorKind } from '@broccoli/web-sdk/api';
import type { CreatedUser } from '@broccoli/web-sdk/auth';
import { idempotencyOutcome } from '@broccoli/web-sdk/hooks';

import { importBatches, type ParsedBulkUser } from './bulk-users.ts';

/**
 * What became of one batch of a bulk import.
 *
 * - `created`: the server created its users and answered with their
 *   passwords.
 * - `createdEarlier`: an earlier send created them, but its answer, with
 *   their passwords, is gone; their passwords must be reset.
 * - `refused`: the server answered and created none of them.
 * - `unknown`: no answer came (a dropped connection, a timeout, a server
 *   error), so the batch may or may not have been created.
 * - `notSent`: an earlier batch did not succeed, so this one was not sent.
 */
export type BatchState =
  | { kind: 'created'; users: CreatedUser[] }
  | { kind: 'createdEarlier' }
  | { kind: 'refused'; error: unknown }
  | { kind: 'unknown'; error: unknown }
  | { kind: 'notSent' };

/** One request of a bulk import: its users, from roster index `start`. */
export interface ImportBatch {
  start: number;
  users: ParsedBulkUser[];
  state: BatchState;
}

/** `users` as the batches an import sends, none sent yet. */
export function planImport(users: readonly ParsedBulkUser[]): ImportBatch[] {
  let start = 0;
  return importBatches(users).map((batch) => {
    const planned: ImportBatch = {
      start,
      users: batch,
      state: { kind: 'notSent' },
    };
    start += batch.length;
    return planned;
  });
}

/** What a batch whose send failed with `error` became. */
export function batchFailure(error: unknown): BatchState {
  switch (idempotencyOutcome(error)) {
    case 'already-done':
      return { kind: 'createdEarlier' };
    case 'outcome-unknown':
    case 'in-progress':
      return { kind: 'unknown', error };
    case null:
      break;
  }
  switch (errorKind(error)) {
    case 'unauthenticated':
    case 'forbidden':
    case 'notFound':
    case 'rateLimited':
    case 'conflict':
    case 'invalid':
      return { kind: 'refused', error };
    case 'network':
    case 'temporary':
    case 'server':
      return { kind: 'unknown', error };
  }
}

/** Whether `batch` is done: its users exist and nothing is left to send. */
function settled(batch: ImportBatch): boolean {
  return (
    batch.state.kind === 'created' || batch.state.kind === 'createdEarlier'
  );
}

/**
 * Sends every batch of `batches` not yet created, in order, each exactly as
 * planned, so a resend of a batch whose answer was lost carries the same
 * idempotency key and the server replays it rather than running it twice.
 * The first batch that does not succeed stops the import: the batches after
 * it keep what is known of them. `onProgress` sees each batch's result.
 */
export async function sendImport(
  batches: readonly ImportBatch[],
  send: (users: ParsedBulkUser[]) => Promise<CreatedUser[]>,
  onProgress?: (batches: ImportBatch[]) => void,
): Promise<ImportBatch[]> {
  const result = [...batches];
  for (const [index, batch] of result.entries()) {
    if (settled(batch)) continue;
    let state: BatchState;
    try {
      state = { kind: 'created', users: await send(batch.users) };
    } catch (error) {
      state = batchFailure(error);
    }
    result[index] = { ...batch, state };
    onProgress?.([...result]);
    if (state.kind !== 'created' && state.kind !== 'createdEarlier') break;
  }
  return result;
}

/** Whether every batch created its users and handed back their passwords. */
export function importSucceeded(batches: readonly ImportBatch[]): boolean {
  return batches.every((batch) => batch.state.kind === 'created');
}

/** The users the import created, with their passwords, in roster order. */
export function createdUsers(batches: readonly ImportBatch[]): CreatedUser[] {
  return batches.flatMap((batch) =>
    batch.state.kind === 'created' ? batch.state.users : [],
  );
}

/** The batches a retry sends: refused, unknown or not sent. */
export function unsettledBatches(
  batches: readonly ImportBatch[],
): ImportBatch[] {
  return batches.filter((batch) => !settled(batch));
}

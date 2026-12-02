import assert from 'node:assert/strict';
import { test } from 'node:test';

import { RequestError } from '@broccoli/web-sdk/api';

import {
  SIGN_IN_ATTEMPTS,
  signInRetryDelay,
  signInRetryNotice,
} from './sign-in-retry.ts';

const busy = (retryAfterMs: number | null) =>
  new RequestError(503, 'SIGN_IN_BUSY', '', undefined, retryAfterMs);

test('a busy sign-in is tried again no sooner than the server asks', () => {
  for (const failures of [1, 2, 3]) {
    const delay = signInRetryDelay(busy(4_000), failures, () => 0);
    assert.ok(delay !== null && delay >= 4_000, `${failures}: ${delay}`);
  }
});

test('busy sign-ins back off, and give up after the last attempt', () => {
  const first = signInRetryDelay(busy(null), 1, () => 0.5);
  const third = signInRetryDelay(busy(null), 3, () => 0.5);
  assert.ok(first !== null && third !== null && third > first);
  assert.equal(
    signInRetryDelay(busy(1_000), SIGN_IN_ATTEMPTS, () => 0),
    null,
  );
});

test('a refusal is never tried again', () => {
  for (const error of [
    new RequestError(401, 'INVALID_CREDENTIALS'),
    new RequestError(429, 'RATE_LIMITED', '', undefined, 30_000),
    new RequestError(400, 'VALIDATION_ERROR'),
    new Error('Unexpected login response'),
  ]) {
    assert.equal(
      signInRetryDelay(error, 1, () => 0),
      null,
      String(error),
    );
  }
});

test('a busy sign-in says many people are signing in; an outage says the service is unavailable', () => {
  assert.equal(signInRetryNotice(busy(null)), 'auth.signInRetrying');
  for (const outage of [
    new RequestError(503, 'DATABASE_UNAVAILABLE'),
    new RequestError(503, 'SERVICE_UNAVAILABLE'),
    new RequestError(null, 'NETWORK_ERROR'),
  ]) {
    assert.equal(
      signInRetryNotice(outage),
      'auth.signInUnavailableRetrying',
      outage.code,
    );
  }
});

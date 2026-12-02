import { isTemporaryApiError, parseApiError } from '@broccoli/web-sdk/api';
import { nextPollDelay } from '@broccoli/web-sdk/hooks';

/** Sign-in attempts the form makes on its own before it shows the failure. */
export const SIGN_IN_ATTEMPTS = 6;

/** The first wait between attempts, which each further failure doubles. */
const SIGN_IN_RETRY_MS = 2_000;

/**
 * How long to wait before trying a sign-in again after `failures` attempts
 * failed with `error`, or `null` to show the failure. Only a busy server
 * (a 503 such as `SIGN_IN_BUSY`, as in the rush when a contest opens) is
 * tried again: the wait doubles with each failure, is spread so the seats
 * of a lab do not ask again together, and is never shorter than the
 * server's `Retry-After`. A refusal (wrong password, too many failures) is
 * the answer.
 */
export function signInRetryDelay(
  error: unknown,
  failures: number,
  random: () => number = Math.random,
): number | null {
  if (failures >= SIGN_IN_ATTEMPTS || !isTemporaryApiError(error)) return null;
  return nextPollDelay(SIGN_IN_RETRY_MS, failures, { random, error });
}

/**
 * What the form says while it waits to try a sign-in again after `error`:
 * many people signing in for a busy server (`SIGN_IN_BUSY`), and an
 * unavailable service for anything else, such as a database outage.
 */
export function signInRetryNotice(
  error: unknown,
): 'auth.signInRetrying' | 'auth.signInUnavailableRetrying' {
  return parseApiError(error)?.code === 'SIGN_IN_BUSY'
    ? 'auth.signInRetrying'
    : 'auth.signInUnavailableRetrying';
}

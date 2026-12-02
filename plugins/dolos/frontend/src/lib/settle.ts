import { type IdempotentResult, TranslatedError } from '@broccoli/web-sdk/api';
import { unsettledMessageKey } from '@broccoli/web-sdk/hooks';

/**
 * The data of a settled request. A request whose outcome is unknown (it may
 * have happened) rejects with the message to show; the refreshed view then
 * says whether it did.
 */
export async function settled<T>(
  request: Promise<IdempotentResult<T>>,
  t: (key: string) => string,
): Promise<T | undefined> {
  const result = await request;
  if (!result.settled) {
    throw new TranslatedError(t(unsettledMessageKey(result.outcome)));
  }
  return result.data;
}

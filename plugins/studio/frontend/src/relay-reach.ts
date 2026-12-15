import { sleep } from '@broccoli/web-sdk/utils';
import { useEffect, useState } from 'react';

/** How often a page checks it reaches the relay. */
const REACH_EVERY_MS = 10_000;

/** How long a check that the relay answers may take. */
const REACH_TIMEOUT_MS = 3_000;

/**
 * Whether this page reaches the media relay at `url`, checked every 10
 * seconds: any answer counts. A page on https reaching for an http relay is
 * blocked, as its team feeds would be. Null with no relay, or before the
 * first check answers.
 */
export function useRelayReach(url: string | null): boolean | null {
  const [reach, setReach] = useState<{ url: string; ok: boolean } | null>(null);
  useEffect(() => {
    if (url === null) return;
    const controller = new AbortController();
    void (async () => {
      while (!controller.signal.aborted) {
        const ok = await fetch(`${url}/`, {
          mode: 'no-cors',
          cache: 'no-store',
          signal: AbortSignal.any([
            controller.signal,
            AbortSignal.timeout(REACH_TIMEOUT_MS),
          ]),
        }).then(
          () => true,
          () => false,
        );
        if (controller.signal.aborted) return;
        setReach({ url, ok });
        await sleep(REACH_EVERY_MS, controller.signal);
      }
    })();
    return () => controller.abort();
  }, [url]);
  return url !== null && reach?.url === url ? reach.ok : null;
}

import { RequestError } from '@broccoli/web-sdk/api';
import { sleep } from '@broccoli/web-sdk/utils';
import { useCallback, useEffect, useRef, useState } from 'react';

import { type CeremonyWrite, useIcpcApi } from '../hooks/useIcpcApi';
import type { Medals, ResolverResponse, WireSpot } from './board';
import { meet, type OnAir, retryDelay } from './on-air';

/**
 * This window's name as a presenter: kept for the tab, so a reload goes on
 * with the ceremony it drove instead of meeting it as another presenter's.
 */
export function presenterId(contestId: number): string {
  const key = `icpc-ceremony-presenter:${contestId}`;
  try {
    const kept = sessionStorage.getItem(key);
    if (kept) return kept;
    const made = crypto.randomUUID();
    sessionStorage.setItem(key, made);
    return made;
  } catch {
    // Storage may be unavailable: this window is a new presenter.
    return crypto.randomUUID();
  }
}

/**
 * Sends each press to the ceremony on air: a start the first time (or a
 * move, going on with this window's own ceremony), then a move per press,
 * numbered so a step back lands and a late send never undoes a newer one.
 * Only the latest press is sent; a failed send is retried with a growing
 * wait. Another presenter's ceremony is left alone until `takeOver`.
 */
export function useOnAir({
  contestId,
  data,
  medals,
  spot,
}: {
  contestId: number;
  data: ResolverResponse;
  medals: Medals;
  /** The spot the presenter's last press shows. */
  spot: WireSpot;
}): { onAir: OnAir; takeOver: () => void } {
  const api = useIcpcApi();
  const [me] = useState(() => presenterId(contestId));
  const [met] = useState(() => meet(data.ceremony, me));
  const [onAir, setOnAir] = useState<OnAir>(
    met.action === 'taken'
      ? { kind: 'taken' }
      : { kind: 'sending', landed: null },
  );
  const latest = useRef(spot);
  latest.current = spot;
  const seq = useRef(met.seq);
  // A ceremony on air, this window's or another's, is moved: it keeps the
  // board it pinned, the one this window loaded.
  const started = useRef(met.action !== 'start');
  const takingOver = useRef(false);
  const blocked = useRef(met.action === 'taken');
  // Wakes the sender when a press comes in while it waits.
  const wake = useRef<(() => void) | null>(null);
  const [run, setRun] = useState(0);

  useEffect(() => {
    wake.current?.();
  }, [spot]);

  useEffect(() => {
    if (blocked.current) return;
    const controller = new AbortController();
    let landed: WireSpot | null = null;
    let failures = 0;
    void (async () => {
      while (!controller.signal.aborted) {
        const want = latest.current;
        seq.current += 1;
        const presenter = me;
        const take = takingOver.current;
        const write: CeremonyWrite = started.current
          ? {
              action: 'move',
              presenter,
              seq: seq.current,
              spot: want,
              take_over: take,
            }
          : {
              action: 'start',
              presenter,
              seq: seq.current,
              spot: want,
              medals,
              take_over: take,
            };
        setOnAir((now) =>
          now.kind === 'retrying' ? now : { kind: 'sending', landed },
        );
        try {
          const result = await api.writeCeremony(contestId, write);
          if (!result.settled) throw new Error(result.outcome);
          started.current = true;
          takingOver.current = false;
          failures = 0;
          const held = result.data?.ceremony;
          if (held && held.presenter === presenter && held.seq > seq.current) {
            // A copy of this window (a duplicated tab) wrote later: number
            // past it and send again.
            seq.current = held.seq;
            continue;
          }
          landed = want;
        } catch (error) {
          if (controller.signal.aborted) return;
          const code = error instanceof RequestError ? error.code : '';
          if (code === 'icpc.CEREMONY_TAKEN') {
            blocked.current = true;
            setOnAir({ kind: 'taken' });
            return;
          }
          if (code === 'icpc.NO_CEREMONY') started.current = false;
          if (code !== 'icpc.CEREMONY_MOVED') {
            failures += 1;
            setOnAir({ kind: 'retrying', landed });
            await new Promise<void>((resume) => {
              wake.current = resume;
              void sleep(retryDelay(failures), controller.signal).then(resume);
            });
            wake.current = null;
          }
          continue;
        }
        if (latest.current !== want) continue;
        setOnAir({ kind: 'synced', landed: want });
        // Wait for the next press.
        await new Promise<void>((resume) => {
          wake.current = resume;
          controller.signal.addEventListener('abort', () => resume(), {
            once: true,
          });
        });
        wake.current = null;
      }
    })();
    return () => controller.abort();
  }, [api, contestId, me, medals, run]);

  const takeOver = useCallback(() => {
    blocked.current = false;
    takingOver.current = true;
    setOnAir({ kind: 'sending', landed: null });
    setRun((n) => n + 1);
  }, []);

  return { onAir, takeOver };
}

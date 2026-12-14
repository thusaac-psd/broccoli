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

export interface OnAirControls {
  onAir: OnAir;
  /** Puts this presenter's presses on the stream, from the one shown now. */
  goOnAir: () => void;
  /** Takes the ceremony off the stream: presses send nothing after it. */
  goOffAir: () => void;
  /** Drives the stream another presenter holds, from the press shown now. */
  takeOver: () => void;
}

/**
 * Sends each press to the ceremony on air, once the presenter puts it
 * there (`live`, or a reload of the window that already drives it): a start
 * the first time, then a move per press, numbered so a step back lands and
 * a late send never undoes a newer one. Only the latest press is sent; a
 * failed send is retried with a growing wait. A reload sends nothing until
 * the next press, so the stream stays where it was. Another presenter's
 * ceremony is left alone until `takeOver`.
 */
export function useOnAir({
  contestId,
  data,
  medals,
  spot,
  live: wanted,
}: {
  contestId: number;
  data: ResolverResponse;
  medals: Medals;
  /** The spot the presenter's last press shows. */
  spot: WireSpot;
  /** Whether the presenter chose to put the ceremony on the stream. */
  live: boolean;
}): OnAirControls {
  const api = useIcpcApi();
  const [me] = useState(() => presenterId(contestId));
  const [met] = useState(() => meet(data.ceremony, me));
  const mine = met.action === 'move';
  const [onAir, setOnAir] = useState<OnAir>(() =>
    met.action === 'taken'
      ? { kind: 'taken' }
      : mine && data.ceremony
        ? { kind: 'synced', landed: data.ceremony.spot }
        : wanted
          ? { kind: 'sending', landed: null }
          : { kind: 'off' },
  );
  // Where the stream stood as the presentation opened, if this window
  // drives it.
  const resumed = useRef(mine ? (data.ceremony?.spot ?? null) : null);
  const latest = useRef(spot);
  latest.current = spot;
  const seq = useRef(met.seq);
  // A ceremony on air, this window's or another's, is moved: it keeps the
  // board it pinned, the one this window loaded.
  const started = useRef(met.action !== 'start');
  const live = useRef(mine || (wanted && met.action === 'start'));
  const takingOver = useRef(false);
  const blocked = useRef(met.action === 'taken');
  // A reload meets the stream where it is: nothing goes until a press.
  const pressed = useRef(!mine);
  const first = useRef(true);
  // Wakes the sender when a press comes in while it waits.
  const wake = useRef<(() => void) | null>(null);
  const [run, setRun] = useState(0);

  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    pressed.current = true;
    wake.current?.();
  }, [spot]);

  useEffect(() => {
    if (blocked.current) return;
    const controller = new AbortController();
    const waitFor = (ms: number | null) =>
      new Promise<void>((resume) => {
        wake.current = resume;
        if (ms === null) {
          controller.signal.addEventListener('abort', () => resume(), {
            once: true,
          });
        } else {
          void sleep(ms, controller.signal).then(resume);
        }
      }).then(() => {
        wake.current = null;
      });
    void (async () => {
      let landed: WireSpot | null = resumed.current;
      let failures = 0;
      // Off the stream: the ceremony this window started comes off it.
      if (!live.current) {
        while (started.current && !controller.signal.aborted) {
          setOnAir({ kind: 'leaving' });
          try {
            const result = await api.writeCeremony(contestId, {
              action: 'stop',
              presenter: me,
            });
            if (!result.settled) throw new Error(result.outcome);
            started.current = false;
          } catch (error) {
            if (controller.signal.aborted) return;
            const code = error instanceof RequestError ? error.code : '';
            // Another presenter holds it now: it is theirs to end.
            if (code === 'icpc.CEREMONY_TAKEN') started.current = false;
            else await waitFor(retryDelay((failures += 1)));
          }
        }
        if (!controller.signal.aborted) setOnAir({ kind: 'off' });
        return;
      }
      while (!controller.signal.aborted) {
        if (!pressed.current) {
          setOnAir({ kind: 'synced', landed: landed ?? { at: 'start' } });
          await waitFor(null);
          continue;
        }
        const want = latest.current;
        seq.current += 1;
        const take = takingOver.current;
        const write: CeremonyWrite = started.current
          ? {
              action: 'move',
              presenter: me,
              seq: seq.current,
              spot: want,
              take_over: take,
            }
          : {
              action: 'start',
              presenter: me,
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
          if (held && held.presenter === me && held.seq > seq.current) {
            // A copy of this window (a duplicated tab) wrote later: number
            // past it and send again.
            seq.current = held.seq;
            continue;
          }
          landed = want;
          resumed.current = want;
        } catch (error) {
          if (controller.signal.aborted) return;
          const code = error instanceof RequestError ? error.code : '';
          if (code === 'icpc.CEREMONY_TAKEN') {
            blocked.current = true;
            started.current = false;
            setOnAir({ kind: 'taken' });
            return;
          }
          if (code === 'icpc.NO_CEREMONY') started.current = false;
          if (code !== 'icpc.CEREMONY_MOVED') {
            failures += 1;
            setOnAir({ kind: 'retrying', landed });
            await waitFor(retryDelay(failures));
          }
          continue;
        }
        if (latest.current !== want) continue;
        setOnAir({ kind: 'synced', landed: want });
        // Wait for the next press.
        await waitFor(null);
      }
    })();
    return () => controller.abort();
  }, [api, contestId, me, medals, run]);

  const goOnAir = useCallback(() => {
    live.current = true;
    pressed.current = true;
    setOnAir({ kind: 'sending', landed: null });
    setRun((n) => n + 1);
  }, []);
  const goOffAir = useCallback(() => {
    live.current = false;
    setRun((n) => n + 1);
  }, []);
  const takeOver = useCallback(() => {
    blocked.current = false;
    live.current = true;
    pressed.current = true;
    takingOver.current = true;
    started.current = true;
    setOnAir({ kind: 'sending', landed: null });
    setRun((n) => n + 1);
  }, []);

  return { onAir, goOnAir, goOffAir, takeOver };
}

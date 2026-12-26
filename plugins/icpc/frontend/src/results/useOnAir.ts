import { RequestError } from '@broccoli/web-sdk/api';
import { sleep } from '@broccoli/web-sdk/utils';
import { useCallback, useEffect, useRef, useState } from 'react';

import type { CeremonyWrite } from '../contract.gen';
import { useIcpcApi } from '../hooks/useIcpcApi';
import {
  boardFingerprint,
  type Medals,
  type ResolverResponse,
  type WireSpot,
} from './board';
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

/** How long a take-over's seek has to show the stream's spot before a
    change of spot counts as a press again. */
const MEET_SETTLE_MS = 1_000;

export interface OnAirControls {
  onAir: OnAir;
  /** Puts this presenter's presses on the stream, from the one shown now. */
  goOnAir: () => void;
  /** Takes the ceremony off the stream: presses send nothing after it. */
  goOffAir: () => void;
  /** Drives the stream another presenter holds: this window moves to the
      stream's spot, and the next press goes on from there. */
  takeOver: () => void;
  /** Settles once no write is on its way to the server. */
  settled: () => Promise<void>;
}

/**
 * Sends each press to the ceremony on air, once the presenter puts it
 * there (`live`, or a reload of the window that already drives it): a start
 * the first time, then a move per press, numbered so a step back lands and
 * a late send never undoes a newer one. A start pins the board as it stands
 * on the server, so this window reads it first and shows it (`onFresh`): the
 * stage and the stream reveal one board. Only the latest press is sent; a
 * failed send is retried with a growing wait. A reload sends nothing until
 * the next press, so the stream stays where it was. Another presenter's
 * ceremony is left alone until `takeOver`, which reads the board the stream
 * pinned and where it stands, and moves this window there through `onMeet`.
 * Each run waits for the write still on its way, so going off the stream
 * while a start is in flight stops the ceremony that start put on it. A
 * window that drives a ceremony but opens off the stream takes it off.
 */
export function useOnAir({
  contestId,
  data,
  medals,
  spot,
  live: wanted,
  onMeet,
  onFresh,
}: {
  contestId: number;
  data: ResolverResponse;
  medals: Medals;
  /** The spot the presenter's last press shows. */
  spot: WireSpot;
  /** Whether the presenter chose to put the ceremony on the stream. */
  live: boolean;
  /** Moves this window to the stream's spot on the board it pinned (`data`,
      read afresh), sending nothing; returns the spot the window then
      shows. */
  onMeet: (spot: WireSpot, data: ResolverResponse) => WireSpot;
  /** Shows the board as it stands now (`data`) in place of the one loaded,
      before the ceremony starts on it; returns the spot the window then
      shows. */
  onFresh: (data: ResolverResponse) => WireSpot;
}): OnAirControls {
  const api = useIcpcApi();
  const [me] = useState(() => presenterId(contestId));
  const [met] = useState(() => meet(data.ceremony, me));
  const mine = met.action === 'move';
  const resumes = mine && wanted;
  const [onAir, setOnAir] = useState<OnAir>(() =>
    met.action === 'taken'
      ? { kind: 'taken' }
      : mine && data.ceremony
        ? wanted
          ? { kind: 'synced', landed: data.ceremony.spot }
          : { kind: 'leaving' }
        : wanted
          ? { kind: 'sending', landed: null }
          : { kind: 'off' },
  );
  // Where the stream stood as the presentation opened, if this window
  // drives it.
  const resumed = useRef(resumes ? (data.ceremony?.spot ?? null) : null);
  const latest = useRef(spot);
  latest.current = spot;
  const seq = useRef(met.seq);
  // A ceremony on air, this window's or another's, is moved: it keeps the
  // board it pinned, the one this window loaded.
  const started = useRef(met.action !== 'start');
  const live = useRef(resumes || (wanted && met.action === 'start'));
  const takingOver = useRef(false);
  const blocked = useRef(met.action === 'taken');
  // A reload meets the stream where it is: nothing goes until a press. A
  // stream still at the start goes to where this window opens the show.
  const pressed = useRef(
    !resumes || (data.ceremony?.spot.at === 'start' && spot.at !== 'start'),
  );
  // The spot shown last, by value: a new board that shows the same spot is
  // no press.
  const seen = useRef(JSON.stringify(spot));
  // The spot a meeting moves this window to: until it shows, nothing the
  // window shows is a press.
  const met_ = useRef<string | null>(null);
  // Set by `takeOver`: read the stream's spot before anything is sent.
  const meeting = useRef(false);
  const meetRef = useRef(onMeet);
  meetRef.current = onMeet;
  const freshRef = useRef(onFresh);
  freshRef.current = onFresh;
  const setup = useRef({ data, medals });
  setup.current = { data, medals };
  // The write on its way, settled either way.
  const inflight = useRef<Promise<void>>(Promise.resolve());
  // Wakes the sender when a press comes in while it waits.
  const wake = useRef<(() => void) | null>(null);
  const [run, setRun] = useState(0);

  useEffect(() => {
    const shown = JSON.stringify(spot);
    if (shown === seen.current) return;
    seen.current = shown;
    if (met_.current !== null) {
      if (met_.current === shown) met_.current = null;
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
    // Every write goes through here, so whether a ceremony is on the
    // stream follows each one that lands, even after this run is gone.
    const send = async (write: CeremonyWrite) => {
      const sent = api.writeCeremony(contestId, write).then((result) => {
        if (result.settled) started.current = write.action !== 'stop';
        return result;
      });
      inflight.current = sent.then(
        () => undefined,
        () => undefined,
      );
      return sent;
    };
    // This window moves itself to `spot`: its change to it is no press.
    const moveTo = (spot: WireSpot) => {
      const landing = JSON.stringify(spot);
      met_.current = landing === seen.current ? null : landing;
      // A seek that never shows its spot must not swallow every press
      // after it.
      setTimeout(() => {
        if (met_.current === landing) met_.current = null;
      }, MEET_SETTLE_MS);
    };
    void (async () => {
      let landed: WireSpot | null = resumed.current;
      let failures = 0;
      // What the last run sent decides what this one does.
      await inflight.current;
      if (controller.signal.aborted) return;
      // Off the stream: the ceremony this window started comes off it.
      if (!live.current) {
        while (started.current && !controller.signal.aborted) {
          setOnAir({ kind: 'leaving' });
          try {
            const result = await send({ action: 'stop', presenter: me });
            if (!result.settled) throw new Error(result.outcome);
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
        if (meeting.current) {
          setOnAir({ kind: 'sending', landed: null });
          try {
            const fresh = await api.getResolver(contestId);
            const now = fresh.ceremony;
            if (controller.signal.aborted) return;
            meeting.current = false;
            failures = 0;
            if (!now) {
              // The ceremony came off the stream meanwhile.
              started.current = false;
              takingOver.current = false;
              live.current = false;
              setOnAir({ kind: 'off' });
              return;
            }
            started.current = true;
            pressed.current = false;
            landed = now.spot;
            resumed.current = now.spot;
            moveTo(meetRef.current(now.spot, fresh));
          } catch {
            if (controller.signal.aborted) return;
            failures += 1;
            setOnAir({ kind: 'retrying', landed: null });
            await waitFor(retryDelay(failures));
          }
          continue;
        }
        if (!pressed.current) {
          setOnAir({ kind: 'synced', landed: landed ?? { at: 'start' } });
          await waitFor(null);
          continue;
        }
        let want = latest.current;
        setOnAir((now) =>
          now.kind === 'retrying' ? now : { kind: 'sending', landed },
        );
        try {
          if (!started.current) {
            const fresh = await api.getResolver(contestId);
            if (controller.signal.aborted) return;
            want = latest.current;
            if (
              !fresh.ceremony &&
              boardFingerprint(fresh) !== boardFingerprint(setup.current.data)
            ) {
              want = freshRef.current(fresh);
              moveTo(want);
            }
          }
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
                medals: setup.current.medals,
                take_over: take,
              };
          const result = await send(write);
          if (!result.settled) throw new Error(result.outcome);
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
        if (JSON.stringify(latest.current) !== JSON.stringify(want)) continue;
        setOnAir({ kind: 'synced', landed: want });
        // Wait for the next press.
        await waitFor(null);
      }
    })();
    return () => controller.abort();
  }, [api, contestId, me, run]);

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
    meeting.current = true;
    takingOver.current = true;
    setOnAir({ kind: 'sending', landed: null });
    setRun((n) => n + 1);
  }, []);
  const settled = useCallback(() => inflight.current, []);

  return { onAir, goOnAir, goOffAir, takeOver, settled };
}

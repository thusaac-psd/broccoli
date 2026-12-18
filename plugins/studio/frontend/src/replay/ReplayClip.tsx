import { serverNow } from '@broccoli/web-sdk/api';
import { type ReactNode, useEffect, useRef, useState } from 'react';

import type { StudioCall } from '../feed/use-screen-feed.ts';
import type { Slot } from '../split.ts';
import {
  clipIn,
  readyInMs,
  type Recorded,
  REPLAY_LENGTH_MS,
  rfc3339,
} from './clip.ts';

/** What the server answers for a replay token. */
interface ReplayToken {
  token: string;
  /** The relay's playback server. */
  base: string;
  /** The team's webcam path on the relay. */
  path: string;
}

type State = 'waiting' | 'loading' | 'playing' | 'failed';

/**
 * The replay on air, played in the program overlay: the team's webcam from
 * 3 s before the verdict to 7 s after, fetched from the relay's recording
 * with a short-lived replay token and played muted from memory. The token
 * rides an `Authorization` header, never an address, so no log or history
 * holds it. It waits until the end of the clip is recorded. Once the clip
 * has played, or cannot be (a drop inside it, no recording), it reports the
 * end, and the server puts back what the replay replaced; the first
 * overlay to report wins.
 */
export function ReplayClip({
  atMs,
  verdictAtMs,
  now,
  call,
  slot,
  fallback,
}: {
  /** When the replay went on air: its name in the show. */
  atMs: number;
  verdictAtMs: number;
  /** Server time, epoch milliseconds. */
  now: number;
  call: StudioCall;
  slot: Slot;
  /** Drawn until the clip plays, and when it cannot. */
  fallback: ReactNode;
}) {
  const ready = readyInMs(verdictAtMs, now) === 0;
  const [state, setState] = useState<State>('waiting');
  const [url, setUrl] = useState<string | null>(null);
  const reported = useRef<number | null>(null);
  const callRef = useRef(call);
  callRef.current = call;

  const report = (unavailable: boolean) => {
    if (reported.current === atMs) return;
    reported.current = atMs;
    void callRef
      .current('replay/end', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ at_ms: atMs, unavailable }),
      })
      .catch(() => {
        // The server ends a replay no overlay reports.
      });
  };
  const reportRef = useRef(report);
  reportRef.current = report;

  useEffect(() => {
    if (!ready) return;
    const abort = new AbortController();
    let made: string | null = null;
    const fail = () => {
      if (abort.signal.aborted) return;
      setState('failed');
      reportRef.current(true);
    };
    setState('loading');
    void (async () => {
      const issued = await callRef.current('replay/token', {
        signal: abort.signal,
      });
      if (!issued.ok) return fail();
      const { token, base, path } = (await issued.json()) as ReplayToken;
      const headers = { Authorization: `Bearer ${token}` };
      const query = new URLSearchParams({ path });
      const listed = await fetch(`${base}/list?${query}`, {
        headers,
        signal: abort.signal,
        cache: 'no-store',
      });
      if (!listed.ok) return fail();
      const start = clipIn(
        (await listed.json()) as Recorded[],
        serverNow() - verdictAtMs,
      );
      if (start === null) return fail();
      query.set('start', rfc3339(start));
      query.set('duration', String(REPLAY_LENGTH_MS / 1000));
      query.set('format', 'fmp4');
      const clip = await fetch(`${base}/get?${query}`, {
        headers,
        signal: abort.signal,
        cache: 'no-store',
      });
      if (!clip.ok) return fail();
      const blob = await clip.blob();
      if (abort.signal.aborted) return;
      made = URL.createObjectURL(blob);
      setUrl(made);
    })().catch(fail);
    return () => {
      abort.abort();
      if (made) URL.revokeObjectURL(made);
    };
  }, [ready, atMs, verdictAtMs]);

  return (
    <div
      className="feed"
      data-state={state}
      data-testid="replay-clip"
      style={{ left: slot.x, top: slot.y, width: slot.w, height: slot.h }}
    >
      {url ? (
        <video
          src={url}
          muted
          autoPlay
          playsInline
          onPlaying={() => setState('playing')}
          onEnded={() => reportRef.current(false)}
          onError={() => {
            setState('failed');
            reportRef.current(true);
          }}
        />
      ) : null}
      {state !== 'playing' ? <div className="fallback">{fallback}</div> : null}
    </div>
  );
}

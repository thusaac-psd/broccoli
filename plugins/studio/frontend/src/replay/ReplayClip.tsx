import { type ReactNode, useEffect, useRef, useState } from 'react';

import type { StudioCall } from '../feed/use-screen-feed.ts';
import type { Slot } from '../split.ts';
import {
  holdsClip,
  readyInMs,
  type Recorded,
  REPLAY_LENGTH_MS,
  rfc3339,
} from './clip.ts';

/** What the server answers for a replay token. */
interface ReplayToken {
  token: string;
  /** The clip the team's own machine sent the relay, when the relay's
      recording does not hold it. */
  clip: string | null;
  /** Where the clip starts in the relay's recording, epoch milliseconds on
      the relay's clock; null before the relay reported. */
  recorded_from_ms: number | null;
  /** The relay's playback server. */
  base: string;
  /** The team's webcam path on the relay. */
  path: string;
}

type State = 'waiting' | 'loading' | 'playing' | 'failed';

/** How long the server has to issue the token and the relay to list the
    recording, and how long the relay has to serve the clip: one that hangs
    makes the replay unavailable at once, and the server puts back what it
    replaced, rather than the photo standing until the server's own clock
    ends the replay. */
export const ASK_TIMEOUT_MS = 3_000;
export const CLIP_TIMEOUT_MS = 6_000;

/** A signal that aborts with `outer`, or `ms` from now. */
function within(outer: AbortSignal, ms: number): AbortSignal {
  const inner = new AbortController();
  const timer = setTimeout(() => inner.abort(), ms);
  const stop = () => {
    clearTimeout(timer);
    inner.abort();
  };
  if (outer.aborted) stop();
  else outer.addEventListener('abort', stop, { once: true });
  inner.signal.addEventListener('abort', () => clearTimeout(timer), {
    once: true,
  });
  return inner.signal;
}

/** Where the relay's recording plays the clip; null when it does not hold
    all of it. */
async function recorded(
  { base, path, recorded_from_ms: from }: ReplayToken,
  headers: HeadersInit,
  signal: AbortSignal,
): Promise<string | null> {
  if (from === null) return null;
  const query = new URLSearchParams({ path });
  const listed = await fetch(`${base}/list?${query}`, {
    headers,
    signal: within(signal, ASK_TIMEOUT_MS),
    cache: 'no-store',
  });
  if (!listed.ok) return null;
  if (!holdsClip((await listed.json()) as Recorded[], from)) return null;
  query.set('start', rfc3339(from));
  query.set('duration', String(REPLAY_LENGTH_MS / 1000));
  query.set('format', 'fmp4');
  return `${base}/get?${query}`;
}

/**
 * The replay on air, played in the program overlay: the team's webcam from
 * 3 s before the verdict to 7 s after, fetched from the relay (the clip the
 * team's machine sent it, or its own recording) with a short-lived replay
 * token and played muted from memory. The token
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
        signal: within(abort.signal, ASK_TIMEOUT_MS),
      });
      if (!issued.ok) return fail();
      const reply = (await issued.json()) as ReplayToken;
      const headers = { Authorization: `Bearer ${reply.token}` };
      const address =
        reply.clip ?? (await recorded(reply, headers, abort.signal));
      if (address === null) return fail();
      // The clip's own signal also bounds reading its body.
      const clip = await fetch(address, {
        headers,
        signal: within(abort.signal, CLIP_TIMEOUT_MS),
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

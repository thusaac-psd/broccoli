/**
 * Where a replay's clip sits in the relay's recording. The verdict is timed
 * on the server's clock and the recording on the relay's. The server hears
 * the relay's clock in each report, so it names the clip's start on the
 * relay's clock (`recorded_from_ms`), and only times of the one clock meet
 * here. The recording's end says nothing of now: it stops when the webcam
 * does.
 */

import { LIMITS } from '../contract.gen.ts';

/** A clip runs this long, from before its verdict to after it. */
export const REPLAY_LENGTH_MS =
  LIMITS.REPLAY_BEFORE_MS + LIMITS.REPLAY_AFTER_MS;
/** A replay plays once this long after its verdict is recorded: its end,
    and a second for the relay to write it. */
export const { REPLAY_READY_MS } = LIMITS;

/** How long the server has to issue the token and the relay to list the
    recording, and how long the relay has to serve the clip: one that hangs
    makes the replay unavailable at once, and the server puts back what it
    replaced, rather than the photo standing until the server's own clock
    ends the replay. All of them fit in the time that clock leaves an overlay
    (`REPLAY_SLACK_MS` in `show.rs`), so it never cuts a clip short. */
export const ASK_TIMEOUT_MS = 3_000;
export const CLIP_TIMEOUT_MS = 6_000;

/** One stretch of recording, as MediaMTX's playback `/list` answers it. */
export interface Recorded {
  /** RFC 3339, on the relay's clock. */
  start: string;
  /** Seconds. */
  duration: number;
}

/** How long until a replay of the verdict at `verdictAtMs` can play, at
    server time `now`: 0 once it can. */
export function readyInMs(verdictAtMs: number, now: number): number {
  return Math.max(0, verdictAtMs + REPLAY_READY_MS - now);
}

/**
 * Whether one stretch of `list` holds all of the clip that starts at
 * `fromMs` on the relay's clock. A drop inside the clip splits the stretch,
 * so a replay is never shown with a hole in it, or shorter than asked.
 */
export function holdsClip(list: Recorded[], fromMs: number): boolean {
  return list.some((each) => {
    const start = Date.parse(each.start);
    const end = start + each.duration * 1000;
    return start <= fromMs && end >= fromMs + REPLAY_LENGTH_MS;
  });
}

/** `ms` as the RFC 3339 time the playback server reads. */
export function rfc3339(ms: number): string {
  return new Date(ms).toISOString();
}

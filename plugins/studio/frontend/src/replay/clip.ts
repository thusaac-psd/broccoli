/**
 * Where a replay's clip sits in the relay's recording. The verdict is timed
 * on the server's clock and the recording on the relay's. The server hears
 * the relay's clock in each report, so it names the clip's start on the
 * relay's clock (`recorded_from_ms`), and only times of the one clock meet
 * here. The recording's end says nothing of now: it stops when the webcam
 * does.
 */

/** A clip runs this long, from 3 s before its verdict to 7 s after. Pinned
    to the server's `show::REPLAY_BEFORE_MS` and `show::REPLAY_AFTER_MS`. */
export const REPLAY_LENGTH_MS = 10_000;
/** A replay plays once this long after its verdict is recorded: its end,
    and a second for the relay to write it (`show::REPLAY_READY_MS`). */
export const REPLAY_READY_MS = 8_000;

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

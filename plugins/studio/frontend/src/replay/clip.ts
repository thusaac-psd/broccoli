/**
 * Where a replay's clip sits in the relay's recording. The verdict is timed
 * on the server's clock and the recording on the relay's, and the two are
 * never compared: the overlay takes the verdict's age on the server's
 * clock, and counts it back from the end of the relay's recording, whose
 * end tracks the relay's own now. Only durations cross from one clock to
 * the other.
 */

/** The clip starts this long before the verdict... */
export const REPLAY_BEFORE_MS = 3_000;
/** ...and runs this long, to 7 s after it. Pinned to the server's
    `show::REPLAY_BEFORE_MS` and `show::REPLAY_AFTER_MS`. */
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
 * The clip of the verdict `ageMs` ago in `list`: its start on the relay's
 * clock, in epoch milliseconds, or null when one stretch of recording does
 * not hold all of it. A drop inside the clip splits the stretch, so a
 * replay is never shown with a hole in it, or shorter than asked.
 */
export function clipIn(list: Recorded[], ageMs: number): number | null {
  const stretches = list
    .map((each) => {
      const start = Date.parse(each.start);
      return { start, end: start + each.duration * 1000 };
    })
    .filter(
      ({ start, end }) =>
        Number.isFinite(start) && Number.isFinite(end) && end > start,
    );
  if (stretches.length === 0) return null;
  const recordedTo = Math.max(...stretches.map(({ end }) => end));
  const from = Math.round(recordedTo - ageMs - REPLAY_BEFORE_MS);
  const to = from + REPLAY_LENGTH_MS;
  return stretches.some(({ start, end }) => start <= from && end >= to)
    ? from
    : null;
}

/** `ms` as the RFC 3339 time the playback server reads. */
export function rfc3339(ms: number): string {
  return new Date(ms).toISOString();
}

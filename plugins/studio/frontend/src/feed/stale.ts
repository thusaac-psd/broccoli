// Whether a page's reads have gone stale: the MC's tablet warns, the
// director's suggestions dim. Kept apart from React so it unit-tests.

/** How long a page may go without news before it says so. */
export const STALE_MS = 5_000;

/** How long one read may take before it is cut and counted failed: a read
    that hangs would otherwise hold every later read of its kind, and the
    page would keep its last frame without ever failing. */
export const READ_TIMEOUT_MS = 10_000;

/** A read as the staleness check needs it (`Source` in the feed). */
interface Read {
  okAt: number | null;
  failed: number | null;
  dirtySince: number | null;
}

/**
 * How long, in milliseconds at `now`, the page has shown `reads` (the show
 * and the board) without news it should have had, or `null` while it is
 * current. While the live stream is up, an unchanged read is current and
 * only a heard change still unread ages it; while the stream is down, or a
 * read fails, every read is as old as its last answer. Only an age of
 * `STALE_MS` or more counts, so one slow read raises nothing. `since` is
 * when the page opened, for a read never answered.
 */
export function notUpdatingFor(
  reads: Read[],
  live: boolean,
  now: number,
  since: number,
): number | null {
  const failing = reads.some((read) => read.failed !== null);
  const ages = reads.map((read) =>
    live && !failing
      ? read.dirtySince === null
        ? 0
        : now - read.dirtySince
      : now - (read.okAt ?? since),
  );
  const age = Math.max(0, ...ages);
  return age >= STALE_MS ? age : null;
}

/**
 * The run feed as a read whose age counts, or none where the server gives
 * this page no runs (403: before the start, and while the contest hides its
 * standings). That is its answer, not a page fallen behind.
 */
export function given<R extends Read>(runs: R): R[] {
  return runs.failed === 403 || (runs.okAt === null && runs.failed === null)
    ? []
    : [runs];
}

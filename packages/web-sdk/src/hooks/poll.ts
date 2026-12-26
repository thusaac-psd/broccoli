import { errorKind, retryAfterOf, retryCanFix } from '../api/errors.ts';
import { backoffDelay } from '../utils/backoff.ts';

/** What `pollInterval` reads of a TanStack query (the `Query` itself). */
export interface PolledQuery<T> {
  state: {
    data: T | undefined;
    error: unknown;
    /** How many fetches succeeded, and how many failed, in all. */
    dataUpdateCount: number;
    errorUpdateCount: number;
  };
}

/**
 * How often anything waiting on a plugin outage (a parked submission, a
 * contest or problem whose plugin is out) is asked whether it is over: it
 * ends only once an administrator acts or the plugin answers again, so
 * rarely, but never not at all.
 */
export const PLUGIN_OUTAGE_POLL_MS = 30_000;

/**
 * How often a view that opened before its contest did asks again (with
 * `opensLater`): rarely, since a wrong link asks as often as an early one.
 */
export const UNOPENED_POLL_MS = 60_000;

/** The longest a failing poll waits for the next one (unless it polls slower). */
export const POLL_BACKOFF_MAX_MS = 30_000;

/**
 * The pace a poll that has never loaded backs off from when its own pace
 * names none: with nothing on screen, "no data yet" never means "stop".
 */
export const UNLOADED_POLL_MS = 1_000;

/**
 * How much earlier than its pace a succeeding poll may ask, as a share of
 * it: seats that loaded a page together drift apart instead of asking the
 * server at the same instant every time. Only earlier, so a pace that names
 * a deadline (a contest's start) is never missed.
 */
export const POLL_SPREAD = 0.1;

/** The longest wait a browser's timer holds; a longer one fires at once. */
const MAX_TIMER_MS = 2 ** 31 - 1;

export interface PollOptions {
  /** Spreads the waits of seats that polled together (default `Math.random`). */
  random?: () => number;
}

export interface PollIntervalOptions extends PollOptions {
  /** How much earlier than its pace a succeeding poll may ask (`POLL_SPREAD`). */
  spread?: number;
  /**
   * Not found may only mean not yet (a contest before it is activated): a
   * query that has never loaded asks again every `UNOPENED_POLL_MS`, less up
   * to `spread`. One that loaded and is then gone stops.
   */
  opensLater?: boolean;
}

export interface PollDelayOptions extends PollOptions {
  /** The latest failure: its `Retry-After` is the shortest wait. */
  error?: unknown;
}

/** Per query: its success count, and its failure count when it last succeeded. */
const lastSuccess = new WeakMap<
  object,
  { dataUpdateCount: number; errorUpdateCount: number }
>();

/** How many polls in a row have failed. */
function failuresInARow(query: PolledQuery<unknown>): number {
  const { error, dataUpdateCount, errorUpdateCount } = query.state;
  let seen = lastSuccess.get(query);
  if (seen?.dataUpdateCount !== dataUpdateCount) {
    seen = {
      dataUpdateCount,
      errorUpdateCount: errorUpdateCount - (error == null ? 0 : 1),
    };
    lastSuccess.set(query, seen);
  }
  return errorUpdateCount - seen.errorUpdateCount;
}

/** Per query: the chances drawn for its latest answer, a success or a failure. */
const drawn = new WeakMap<object, { answer: string; chances: number[] }>();

/**
 * The chances of `query`'s `answer`, drawn from `random` on first use and the
 * same ever after: every wait drawn for one answer is drawn once, at any
 * pace. TanStack asks on every render and restarts its timer whenever the
 * answer changes, so a wait drawn again at every ask would never end; and
 * views that read one query at different paces each keep theirs, from one
 * draw per answer however many paces they ask at.
 */
function chancesOf(
  query: object,
  answer: string,
  random: () => number,
): () => number {
  let entry = drawn.get(query);
  if (entry?.answer !== answer) {
    entry = { answer, chances: [] };
    drawn.set(query, entry);
  }
  const { chances } = entry;
  let next = 0;
  return () => {
    if (next === chances.length) chances.push(random());
    return chances[next++];
  };
}

/**
 * The wait before the next poll at `pace` after `failures` failed polls in a
 * row: the pace while polls succeed; while they fail, a doubling backoff up
 * to `POLL_BACKOFF_MAX_MS`, spread by jitter so seats that failed together
 * do not ask again at the same instant, and never shorter than the pace.
 * When the latest failure carries a `Retry-After`, the wait is at least that,
 * spread up to twice it, so seats the server told the same thing do not
 * come back at the same instant either. Every poller and retry, a TanStack
 * query (`pollInterval`, the query client's `retryDelay`) or a hand-run
 * loop, waits this.
 */
export function nextPollDelay(
  pace: number,
  failures: number,
  { random = Math.random, error }: PollDelayOptions = {},
): number {
  if (failures === 0) return pace;
  const policy = { baseMs: pace, maxMs: Math.max(pace, POLL_BACKOFF_MAX_MS) };
  const backoff = Math.max(pace, backoffDelay(failures, policy, random));
  const retryAfter = retryAfterOf(error);
  if (retryAfter === null) return backoff;
  return Math.max(backoff, Math.round(retryAfter * (1 + random())));
}

/**
 * The `refetchInterval` of every query that polls. `every` is the pace, or
 * the pace for the data at hand (`false` stops: a final verdict, an ended
 * contest).
 *
 * - While polls succeed, each wait strays up to `spread` of the pace either
 *   way, drawn once per answer: seats that opened a page together do not
 *   keep polling in step.
 * - While polls fail, the last good data stays on screen (show the
 *   `refreshError` of `useQueryState`) and each failure doubles the wait, up to
 *   `POLL_BACKOFF_MAX_MS` and spread by jitter: a server in trouble is not
 *   asked once a second by every seat at once.
 * - A poll that has never loaded backs off the same way whatever `every`
 *   says, from `UNLOADED_POLL_MS` when it names no pace: a page opened while
 *   the server was down fills in once it is back. `useQueryState` keeps the
 *   error on screen while each poll asks again.
 * - A refresh that failed for want of an answer (the server or the network
 *   was down) is asked over the same way, even at a pace of `false`: data
 *   nothing polls (a problem's statement) catches up once the server is back.
 * - A failure asking again cannot change (no permission, gone) stops, but
 *   for a not found that may turn with time (`opensLater`).
 * - The answer is a function of the query's state and the pace alone:
 *   TanStack asks for it on every render and restarts its timer whenever it
 *   changes. Views that read one query at different paces each keep theirs.
 */
export function pollInterval<T>(
  every: number | ((data: T | undefined) => number | false),
  {
    random = Math.random,
    spread = POLL_SPREAD,
    opensLater = false,
  }: PollIntervalOptions = {},
): (query: object) => number | false {
  // Takes any object, so TanStack infers none of the query's types from it;
  // what TanStack passes is a `Query`, which has what `PolledQuery` reads.
  return (polled) => {
    const query = polled as PolledQuery<T>;
    const { state } = query;
    const pace = typeof every === 'number' ? every : every(state.data);
    const failures = failuresInARow(query);
    if (state.error == null) {
      if (pace === false) return pace;
      if (spread === 0) return Math.min(pace, MAX_TIMER_MS);
      const chance = chancesOf(query, `ok ${state.dataUpdateCount}`, random);
      return Math.min(MAX_TIMER_MS, Math.round(pace * (1 - spread * chance())));
    }
    const kind = errorKind(state.error);
    if (kind === 'notFound' && opensLater && state.data === undefined) {
      const answer = `error ${state.errorUpdateCount}`;
      const chance = chancesOf(query, answer, random);
      return Math.round(UNOPENED_POLL_MS * (1 - spread * chance()));
    }
    if (kind === 'forbidden' || kind === 'notFound') return false;
    // With nothing on screen, a pace of `false` ("no data yet") never stops;
    // with data, a failure that passes by itself is asked over again.
    const base =
      pace === false && (state.data === undefined || retryCanFix(kind))
        ? UNLOADED_POLL_MS
        : pace;
    if (base === false) return false;
    return nextPollDelay(base, failures, {
      random: chancesOf(query, `error ${state.errorUpdateCount}`, random),
      error: state.error,
    });
  };
}

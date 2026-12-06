import { parseApiError } from '@broccoli/web-sdk/api';
import { nextPollDelay } from '@broccoli/web-sdk/hooks';
import {
  type CodeRun,
  JUDGING_POLL_MS,
  type Submission,
  submissionPhase,
  submissionPollPace,
} from '@broccoli/web-sdk/submission';

// The submissions and code runs started from one problem page, each moving
// through `submitting -> polling -> done`. From `submitting` the server may
// refuse the attempt (`rejected`: nothing was created, so there is no
// submission to show or poll, only the reason); `error` is a submission the
// page can no longer follow (gone, hidden, or signed out). `done`,
// `rejected` and `error` are final: no late response, retry or poll can move
// an entry out of them, and the next attempt replaces a rejection. Actions
// for entries that no longer exist (the problem changed while a submit was
// in flight) change nothing.

export type EntryStatus =
  | 'submitting'
  | 'polling'
  | 'done'
  | 'rejected'
  | 'error';

export interface SubmissionEntry {
  /** Unique client-side ID for this entry */
  id: number;
  submission: Submission | null;
  /**
   * The submission's id once the server accepted it, before a poll has
   * fetched the submission itself (an admin fan-out only learns the id).
   */
  submissionId?: number;
  codeRun: CodeRun | null;
  status: EntryStatus;
  /** Why it was refused (`rejected`) or could not be followed (`error`). */
  error: unknown;
  /** True for "run code" entries */
  isRun?: boolean;
  /**
   * Shared key linking sibling entries created together by an admin fan-out
   * (one submit, N pinned submissions). Entries with the same groupKey are
   * rendered together as a comparison strip.
   */
  groupKey?: string;
  /**
   * Worker this entry was pinned to, if any. Used by the comparison strip and
   * the per-row label.
   */
  targetWorkerId?: string;
}

/** What the server reported for an entry. */
export type EntryResult =
  | { submission: Submission; codeRun?: never }
  | { codeRun: CodeRun; submission?: never };

/**
 * How often an entry with this result is polled (`submissionPollPace`):
 * `false` once nothing more can change, which makes the entry `done`.
 */
export function resultPace(result: EntryResult): number | false {
  return submissionPollPace(result.codeRun ?? result.submission);
}

export type EntryAction =
  | { type: 'added'; entries: SubmissionEntry[] }
  /** The server accepted the submit or run. */
  | { type: 'accepted'; id: number; result: EntryResult }
  /** The server accepted a submission but returned only its id. */
  | { type: 'accepted'; id: number; submissionId: number; result?: never }
  | { type: 'polled'; id: number; result: EntryResult }
  /** The server refused the submit or run: nothing was created. */
  | { type: 'rejected'; id: number; error: unknown }
  | { type: 'failed'; id: number; error: unknown }
  /**
   * What the viewer may see of a settled submission changed (a plugin
   * unlocked its hidden outcome): every `done` entry of it takes `result`.
   */
  | { type: 'reread'; submissionId: number; result: EntryResult }
  /** The entry has nothing to show here (it is in the submissions list). */
  | { type: 'withdrawn'; id: number }
  | { type: 'reset' };

/** The statuses each action may move an entry out of. */
const FROM: Record<
  Exclude<EntryAction['type'], 'added' | 'withdrawn' | 'reset' | 'reread'>,
  ReadonlySet<EntryStatus>
> = {
  accepted: new Set(['submitting']),
  rejected: new Set(['submitting']),
  polled: new Set(['polling']),
  failed: new Set(['submitting', 'polling']),
};

function withResult(
  entry: SubmissionEntry,
  result: EntryResult,
): SubmissionEntry {
  return {
    ...entry,
    ...(result.codeRun
      ? { codeRun: result.codeRun }
      : { submission: result.submission }),
    status: resultPace(result) === false ? 'done' : 'polling',
  };
}

export function entriesReducer(
  entries: SubmissionEntry[],
  action: EntryAction,
): SubmissionEntry[] {
  switch (action.type) {
    case 'added':
      return [
        ...action.entries,
        ...entries.filter((e) => e.status !== 'rejected'),
      ];
    case 'withdrawn':
      return entries.some((e) => e.id === action.id)
        ? entries.filter((e) => e.id !== action.id)
        : entries;
    case 'reset':
      return entries.length === 0 ? entries : [];
    case 'reread': {
      const rereads = (e: SubmissionEntry) =>
        e.status === 'done' &&
        !e.isRun &&
        e.submission?.id === action.submissionId;
      return entries.some(rereads)
        ? entries.map((e) => (rereads(e) ? withResult(e, action.result) : e))
        : entries;
    }
    case 'accepted':
    case 'polled':
    case 'rejected':
    case 'failed': {
      const index = entries.findIndex((e) => e.id === action.id);
      const entry = entries[index];
      if (!entry || !FROM[action.type].has(entry.status)) return entries;
      const next =
        action.type === 'rejected'
          ? { ...entry, status: 'rejected' as const, error: action.error }
          : action.type === 'failed'
            ? { ...entry, status: 'error' as const, error: action.error }
            : action.result
              ? withResult(entry, action.result)
              : {
                  ...entry,
                  submissionId: action.submissionId,
                  status: 'polling' as const,
                };
      return entries.map((e, i) => (i === index ? next : e));
    }
  }
}

/** The submission or code run an entry last heard of, if any. */
function lastResult(entry: SubmissionEntry): Submission | CodeRun | null {
  return entry.isRun ? entry.codeRun : entry.submission;
}

/**
 * Whether an entry shows as in progress (a spinner, a busy submit button):
 * while it is sent, and while its submission is being judged
 * (`submissionPhase`). One its contest's plugin parks is polled but not in
 * progress.
 */
/**
 * Whether a submission (not a code run) is on its way to the server and not
 * yet answered: Submit waits for it, so one click sends one submission.
 * Judging does not hold Submit back.
 */
export function submitInFlight(entries: readonly SubmissionEntry[]): boolean {
  return entries.some((entry) => !entry.isRun && entry.status === 'submitting');
}

export function entryInProgress(entry: SubmissionEntry): boolean {
  if (entry.status === 'submitting') return true;
  if (entry.status !== 'polling') return false;
  const last = lastResult(entry);
  return !last || submissionPhase(last) === 'judging';
}

/** What an entry in `polling` polls: its submission or its code run. */
export interface PollTarget {
  kind: 'submission' | 'codeRun';
  id: number;
  /** The pace the entry's last result asks for. */
  pace: number;
}

export function pollTarget(entry: SubmissionEntry): PollTarget | null {
  if (entry.status !== 'polling') return null;
  const last = lastResult(entry);
  // An entry in `polling` never holds a result that settles it; one known
  // only by id is being judged until its first poll says otherwise.
  const pace = last ? submissionPollPace(last) : JUDGING_POLL_MS;
  if (pace === false) return null;
  if (entry.isRun) {
    return entry.codeRun
      ? { kind: 'codeRun', id: entry.codeRun.id, pace }
      : null;
  }
  const id = entry.submission?.id ?? entry.submissionId;
  return id === undefined ? null : { kind: 'submission', id, pace };
}

/**
 * The codes of a refusal that says the page's view of what is open is stale.
 * A plugin the work needs is out (its contest type's, its evaluator, its
 * checker, its language's): disabled, loaded on no server or not on this
 * one, or not answering. Or the contest, or the contestant alone, is
 * paused. Whatever the page shows of what is open (a pause or outage, the
 * problem's closed languages, the registries) is read again.
 */
const STALE_VIEW_REFUSALS: ReadonlySet<string> = new Set([
  'CONTEST_PAUSED',
  'CONTEST_TYPE_DISABLED',
  'CONTEST_TYPE_UNAVAILABLE',
  'PARTICIPANT_PAUSED',
  'PLUGIN_DISABLED',
  'PLUGIN_NOT_LOADED',
  'PLUGIN_NOT_LOADED_HERE',
  'PLUGIN_UNAVAILABLE',
]);

export function isStaleViewRefusal(error: unknown): boolean {
  const code = parseApiError(error)?.code;
  return code !== undefined && STALE_VIEW_REFUSALS.has(code);
}

/** One poll: the result, or the HTTP status and body of a failed request. */
export type PollResponse =
  | { ok: true; result: EntryResult }
  | { ok: false; status: number | null; error: unknown };

export interface PollDeps {
  fetch: (signal: AbortSignal) => Promise<PollResponse>;
  sleep: (ms: number, signal: AbortSignal) => Promise<void>;
  dispatch: (action: EntryAction) => void;
  /** Whether nobody is signed in (as opposed to a token being renewed). */
  isSignedOut: () => boolean;
  /** Spreads the backoff of seats that failed together (`Math.random`). */
  random?: () => number;
}

/**
 * Whether asking again cannot change a failed poll's answer: the entry is
 * gone or hidden from this user (403, 404), or a 401 arrived with nobody
 * signed in. A 401 while a session exists only means its token is being
 * renewed (after a laptop wakes, say), so polling carries on.
 */
export function isPermanentPollFailure(
  status: number | null,
  signedOut: boolean,
): boolean {
  return status === 403 || status === 404 || (status === 401 && signedOut);
}

/**
 * Poll one entry until it is final, one request at a time: the next poll is
 * scheduled only once the previous one has answered, so responses can never
 * arrive out of order. Each wait is `nextPollDelay` at the pace the last
 * result asks for (`resultPace`), starting from `pace`: transient failures
 * back off with jitter; a permanent one fails the entry. Stops when `signal`
 * aborts.
 */
export async function pollEntry(
  entryId: number,
  initialPace: number,
  signal: AbortSignal,
  deps: PollDeps,
): Promise<void> {
  let pace = initialPace;
  // Consecutive transient failures, and the latest of them.
  let failures = 0;
  let lastError: unknown = null;
  while (!signal.aborted) {
    await deps.sleep(
      nextPollDelay(pace, failures, { random: deps.random, error: lastError }),
      signal,
    );
    if (signal.aborted) return;
    let response: PollResponse;
    try {
      response = await deps.fetch(signal);
    } catch (error) {
      response = { ok: false, status: null, error };
    }
    if (signal.aborted) return;
    if (response.ok) {
      deps.dispatch({ type: 'polled', id: entryId, result: response.result });
      const next = resultPace(response.result);
      if (next === false) return;
      pace = next;
      failures = 0;
      lastError = null;
    } else if (isPermanentPollFailure(response.status, deps.isSignedOut())) {
      deps.dispatch({
        type: 'failed',
        id: entryId,
        error: response.error,
      });
      return;
    } else {
      failures += 1;
      lastError = response.error;
    }
  }
}

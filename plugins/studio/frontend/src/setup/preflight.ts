// The broadcast's preflight: what must hold before going on air, each with
// its state and what to do about it. Decided here, apart from React, so the
// rules unit-test.
import type { Standing } from '../console/model.ts';
import { LIMITS } from '../contract.gen.ts';
import type { FeedSettings, Show } from '../feed/types.ts';
import type { SuggestionsState } from '../suggestions/suggestions.ts';

export type CheckState = 'ok' | 'warn' | 'fail' | 'unknown';

/** One line of the preflight: its key (for its text) and how it stands. */
export interface Check {
  id:
    | 'key'
    | 'overlays'
    | 'healthy'
    | 'release'
    | 'boardFeed'
    | 'boardTeams'
    | 'runFeed'
    | 'relay'
    | 'enrolCode'
    | 'machines'
    | 'results'
    | 'director'
    | 'onAir';
  state: CheckState;
  /** Why it stands so: for a line that is not ok, which fix to show; for
      an ok line, a note. */
  reason?: string;
  /** Values the line's text names. */
  values?: Record<string, string | number>;
}

/**
 * How a read with the broadcast key stands: null while not answered yet,
 * `{ failed }` with the status while it fails (0 when no server answered),
 * or what it read.
 */
export type Read<T> = null | { failed: number } | { data: T };

export interface PreflightInput {
  /** Keys that are live and not a console's own. */
  overlayKeys: number;
  /** Overlay sources by how they stand; null while not read. */
  sources: { standing: Standing; release: string }[] | null;
  /** The release this page loaded: what a fresh overlay loads. */
  release: string;
  board: Read<{ teams: number; full: boolean }>;
  /** Whether the run feed reads; a contest type may serve none. */
  runs: Read<unknown>;
  /** Whether the contest has started, null or left out while not read.
      Before the start the run feed is hidden, so its 403 is expected. */
  started?: boolean | null;
  show: Read<Show>;
  /** The team feeds' relay; null while not read. */
  relay: RelayInput | null;
  /** The contest has started and the capture machines' enrolment code
      still works, so anyone holding it can enrol a machine. */
  codeLiveWhileRunning?: boolean;
  /** Whether the contest's results are public now, how its type holds
      them while it runs, whether it has ended, and whether staff let
      screens on air while results are held; null while not read. */
  results?: {
    results: FeedSettings['results'];
    hold: FeedSettings['hold'];
    ended: boolean;
    whileHeld: boolean;
  } | null;
  /** The director's suggestions as this page reads them, null while not
      read; left out, the page shows no director line. */
  director?: SuggestionsState | null;
  /** The capture machines, when any enrolled: how many need someone, and
      how many cannot capture their screen because it runs on Wayland. */
  machines?: {
    attention: number;
    /** Machines whose team the seat plan has at another machine. */
    offPlan: number;
    wayland: number;
    noTee: number;
    /** Machines that gave up bringing back a lost small copy. */
    copyLost: number;
    /** With on-demand feeds on, machines that send every feed at full
        rate, and the first one's reason. */
    fullRate: number;
    fullRateWhy?: string;
  };
}

export interface RelayInput {
  /** The relay address the overlays play from; null with feeds off. */
  saved: string | null;
  /** Seconds since the relay last reported; null before it ever has. */
  heardSecsAgo: number | null;
  /** The addresses the relay machine reported for itself. */
  addresses: string[];
  /** Whether this browser reaches `saved`; null while checking. Only
      asked while no overlay reports, as the overlays say for themselves. */
  reachable: boolean | null;
  /** This page is served over https, whose pages browsers keep from
      playing an http relay. */
  secure?: boolean;
}

/** A relay silent this long has stopped: it reports every 2 seconds. */
const { RELAY_QUIET_SECS } = LIMITS;

/** An address that names its host by IPv4 address, as the relay reports. */
const BY_IP = /^https?:\/\/\d{1,3}(\.\d{1,3}){3}(:\d+)?$/;

/** The relay line, or none for a contest that uses no team feeds. */
function relayLine(
  relay: RelayInput | null,
  sources: PreflightInput['sources'],
): Check | null {
  if (relay === null) return { id: 'relay', state: 'unknown' };
  const { saved, heardSecsAgo, addresses, reachable, secure } = relay;
  if (saved === null) {
    return heardSecsAgo === null
      ? null
      : { id: 'relay', state: 'warn', reason: 'unset' };
  }
  if (heardSecsAgo === null || heardSecsAgo >= RELAY_QUIET_SECS) {
    return { id: 'relay', state: 'fail', reason: 'silent' };
  }
  // The overlays play the feeds, so what they report wins over this page.
  const reporting = (sources ?? []).filter((s) => s.standing !== 'silent');
  const cut = reporting.filter((s) => s.standing === 'degraded').length;
  if (cut > 0) {
    return {
      id: 'relay',
      state: 'fail',
      reason: 'overlays',
      values: { count: cut },
    };
  }
  // Staff pages on https (the console's monitors, playback) can't play an
  // http relay, whatever the overlays report.
  if (secure && saved.startsWith('http:')) {
    return {
      id: 'relay',
      state: 'warn',
      reason: 'mixed',
      values: { address: saved },
    };
  }
  if (reporting.length === 0 && reachable === null) {
    return { id: 'relay', state: 'unknown' };
  }
  if (reporting.length === 0 && !reachable) {
    return {
      id: 'relay',
      state: 'fail',
      reason: 'unreachable',
      values: { address: saved },
    };
  }
  if (addresses.length > 0 && BY_IP.test(saved) && !addresses.includes(saved)) {
    return {
      id: 'relay',
      state: 'warn',
      reason: 'elsewhere',
      values: { address: saved },
    };
  }
  return { id: 'relay', state: 'ok' };
}

/**
 * The results line, while the contest has not ended, when its type holds
 * results for the whole of it (always, until the end, or until the reveal
 * after it), or cannot say. A freeze holds them only for a last stretch,
 * which the board already shows.
 */
function resultsLine(results: PreflightInput['results']): Check | null {
  if (!results || results.ended) return null;
  const screens = results.whileHeld ? 'Screens' : '';
  const reason =
    results.results === 'unknown' || results.hold === 'unknown'
      ? 'unknown'
      : results.hold === 'always'
        ? 'always'
        : results.hold === 'until_end'
          ? 'untilEnd'
          : results.hold === 'until_reveal'
            ? 'untilReveal'
            : null;
  return reason
    ? { id: 'results', state: 'warn', reason: `${reason}${screens}` }
    : null;
}

/** A feed line: unknown while reading, its failure, or ok. A 404 is the
    contest type serving no such feed, which `missing` rates. */
function feedLine(
  id: 'boardFeed' | 'runFeed',
  read: Read<unknown>,
  missing: CheckState,
): Check {
  if (read === null) return { id, state: 'unknown' };
  if ('failed' in read) {
    return read.failed === 404
      ? { id, state: missing, reason: 'missing' }
      : {
          id,
          state: 'fail',
          reason: 'failed',
          values: { status: read.failed },
        };
  }
  return { id, state: 'ok' };
}

export function preflight(input: PreflightInput): Check[] {
  const checks: Check[] = [];
  checks.push({ id: 'key', state: input.overlayKeys > 0 ? 'ok' : 'fail' });

  if (input.sources === null) {
    checks.push({ id: 'overlays', state: 'unknown' });
  } else {
    const reporting = input.sources.filter((s) => s.standing !== 'silent');
    checks.push({
      id: 'overlays',
      state: reporting.length > 0 ? 'ok' : 'fail',
      values: { count: reporting.length },
    });
    // An overlay without team feeds is still on Program: the relay line
    // says so.
    const troubled = input.sources.filter(
      (s) => s.standing !== 'live' && s.standing !== 'degraded',
    );
    checks.push({
      id: 'healthy',
      state:
        input.sources.length === 0
          ? 'unknown'
          : troubled.length === 0
            ? 'ok'
            : 'fail',
      values: { count: troubled.length },
    });
    const stale = input.sources.filter(
      (s) => s.standing !== 'silent' && s.release !== input.release,
    );
    checks.push({
      id: 'release',
      state:
        input.sources.length === 0 ? 'unknown' : stale.length ? 'warn' : 'ok',
      values: { count: stale.length },
    });
  }

  checks.push(feedLine('boardFeed', input.board, 'fail'));
  if (input.board !== null && 'data' in input.board) {
    const { teams, full } = input.board.data;
    checks.push(
      !full
        ? {
            id: 'boardTeams',
            state: 'fail',
            reason: 'private',
            values: { count: 0 },
          }
        : teams === 0
          ? {
              id: 'boardTeams',
              state: 'fail',
              reason: 'empty',
              values: { count: 0 },
            }
          : { id: 'boardTeams', state: 'ok', values: { count: teams } },
    );
  }
  // Without runs the board still shows; only the first-solve and ticker
  // scenes go without.
  const runsHidden =
    input.started === false &&
    input.runs !== null &&
    'failed' in input.runs &&
    input.runs.failed === 403;
  checks.push(
    runsHidden
      ? { id: 'runFeed', state: 'ok', reason: 'hidden' }
      : feedLine('runFeed', input.runs, 'warn'),
  );
  const relay = relayLine(input.relay, input.sources);
  if (relay) checks.push(relay);
  const results = resultsLine(input.results);
  if (results) checks.push(results);
  if (input.codeLiveWhileRunning) {
    checks.push({ id: 'enrolCode', state: 'warn' });
  }
  const { machines } = input;
  if (machines) {
    checks.push(
      machines.wayland > 0
        ? {
            id: 'machines',
            state: 'warn',
            reason: 'wayland',
            values: { count: machines.wayland },
          }
        : machines.offPlan > 0
          ? {
              id: 'machines',
              state: 'warn',
              reason: 'offPlan',
              values: { count: machines.offPlan },
            }
          : machines.attention > 0
            ? {
                id: 'machines',
                state: 'warn',
                reason: 'attention',
                values: { count: machines.attention },
              }
            : machines.fullRate > 0
              ? {
                  id: 'machines',
                  state: 'warn',
                  reason: 'fullRate',
                  values: {
                    count: machines.fullRate,
                    why: machines.fullRateWhy ?? '',
                  },
                }
              : machines.copyLost > 0
                ? {
                    id: 'machines',
                    state: 'warn',
                    reason: 'copyLost',
                    values: { count: machines.copyLost },
                  }
                : machines.noTee > 0
                  ? {
                      id: 'machines',
                      state: 'warn',
                      reason: 'noTee',
                      values: { count: machines.noTee },
                    }
                  : { id: 'machines', state: 'ok' },
    );
  }

  // The director posts from before the start, so a pre-show check proves
  // its key and its machine; Auto and the suggestions need it, the rest of
  // the broadcast does not.
  const { director } = input;
  if (director !== undefined) {
    checks.push(
      director === null
        ? { id: 'director', state: 'unknown' }
        : director.state === 'live'
          ? { id: 'director', state: 'ok' }
          : director.state === 'never'
            ? { id: 'director', state: 'warn', reason: 'never' }
            : {
                id: 'director',
                state: 'warn',
                reason: 'stopped',
                values: { seconds: Math.round(director.sinceMs / 1000) },
              },
    );
  }

  const { show } = input;
  checks.push(
    show === null
      ? { id: 'onAir', state: 'unknown' }
      : 'failed' in show
        ? {
            id: 'onAir',
            state: 'fail',
            reason: 'failed',
            values: { status: show.failed },
          }
        : show.data.program.scene === 'blank'
          ? { id: 'onAir', state: 'warn', reason: 'blank' }
          : { id: 'onAir', state: 'ok' },
  );
  return checks;
}

/** The worst state among `checks`: what the page's summary says. */
export function overall(checks: Check[]): CheckState {
  const order: CheckState[] = ['fail', 'unknown', 'warn', 'ok'];
  for (const state of order) {
    if (checks.some((check) => check.state === state)) return state;
  }
  return 'ok';
}

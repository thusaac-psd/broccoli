// The broadcast's preflight: what must hold before going on air, each with
// its state and what to do about it. Decided here, apart from React, so the
// rules unit-test.
import type { Standing } from '../console/model.ts';
import type { Show } from '../feed/types.ts';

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
    | 'onAir';
  state: CheckState;
  /** Which of the line's fixes applies, when it has more than one. */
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
  show: Read<Show>;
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
    const troubled = input.sources.filter((s) => s.standing !== 'live');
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
  checks.push(feedLine('runFeed', input.runs, 'warn'));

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

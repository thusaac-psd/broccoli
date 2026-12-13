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
    | 'onAir';
  state: CheckState;
  /** Values the line's text names. */
  values?: Record<string, string | number>;
}

export interface PreflightInput {
  /** Keys that are live and not a console's own. */
  overlayKeys: number;
  /** Overlay sources by how they stand; null while not read. */
  sources: { standing: Standing; release: string }[] | null;
  /** The release this page loaded: what a fresh overlay loads. */
  release: string;
  /**
   * How the board reads with a broadcast key: `missing` when the contest
   * type serves no board feed, null while not read.
   */
  board: { teams: number; full: boolean } | 'missing' | null;
  show: Show | null;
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

  if (input.board === null) {
    checks.push({ id: 'boardFeed', state: 'unknown' });
  } else if (input.board === 'missing') {
    checks.push({ id: 'boardFeed', state: 'fail' });
  } else {
    checks.push({ id: 'boardFeed', state: 'ok' });
    checks.push({
      id: 'boardTeams',
      state: input.board.full && input.board.teams > 0 ? 'ok' : 'fail',
      values: { count: input.board.teams },
    });
  }

  checks.push({
    id: 'onAir',
    state:
      input.show === null
        ? 'unknown'
        : input.show.program.scene === 'blank'
          ? 'warn'
          : 'ok',
  });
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

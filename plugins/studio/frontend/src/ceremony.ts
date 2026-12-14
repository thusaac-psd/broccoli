// The ceremony scene's decisions, kept apart from React so they unit-test:
// the board it draws and what the stage panel says of the last press. Both
// read only the ceremony feed, which carries nothing the presenter has not
// revealed.
import type { BoardFeed, CeremonyFeed, CeremonyRow } from './feed/types.ts';

/** The ceremony's rows as a board the scoreboard draws: never held back. */
export function ceremonyBoard(feed: CeremonyFeed): BoardFeed {
  return {
    held_back: false,
    full: true,
    problems: feed.problems,
    rows: feed.rows,
  };
}

/** What the stage panel says of the last press. */
export type StageLine =
  /** A cell is about to open: its problem, never its result. */
  | { kind: 'opening'; row: CeremonyRow; label: string }
  | { kind: 'solved' | 'rejected'; row: CeremonyRow; label: string }
  | { kind: 'placed'; row: CeremonyRow; rank: number }
  | {
      kind: 'awarded';
      row: CeremonyRow;
      rank: number;
      labelKey: string;
      tier: number;
    }
  | null;

/** The stage panel's line for the feed's focus, or null before the first press. */
export function stageLine(feed: CeremonyFeed): StageLine {
  const focus = feed.focus;
  if (!focus) return null;
  const row = feed.rows.find((r) => r.user_id === focus.user_id);
  if (!row) return null;
  const problem =
    focus.problem !== undefined ? feed.problems[focus.problem] : undefined;
  switch (focus.moment) {
    case 'armed':
      return problem ? { kind: 'opening', row, label: problem.label } : null;
    case 'revealed': {
      if (!problem || focus.problem === undefined) return null;
      const cell = row.cells[focus.problem];
      return {
        kind: cell?.status === 'solved' ? 'solved' : 'rejected',
        row,
        label: problem.label,
      };
    }
    case 'placed':
      return row.rank !== undefined
        ? { kind: 'placed', row, rank: row.rank }
        : null;
    case 'awarded':
      return row.rank !== undefined && row.award
        ? {
            kind: 'awarded',
            row,
            rank: row.rank,
            labelKey: row.award.label_key,
            tier: row.award.tier,
          }
        : null;
    default:
      return focus.moment satisfies never;
  }
}

/** The colour an award's tier wears: the medal lines' for the top three. */
export function tierLook(tier: number): 'gold' | 'silver' | 'bronze' | 'brand' {
  return tier === 1
    ? 'gold'
    : tier === 2
      ? 'silver'
      : tier === 3
        ? 'bronze'
        : 'brand';
}

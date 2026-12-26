// What the MC can add to a suggestion from the public board: where its team
// stands, how far the team above is, and how its problem goes for everyone.
// Kept apart from React so it unit-tests.
import type { BoardFeed } from '../feed/types.ts';
import {
  countedRows,
  type Gap,
  gapTo,
  hidesTotals,
  isScored,
  placeOf,
} from '../standing.ts';
import { type Suggestion, suggestionTeam } from './suggestions.ts';

export interface SuggestionContext {
  /** The team's place now. */
  rank?: number;
  /** The team just above, and how far, in the board's own terms. */
  above?: { name: string; gap: Gap };
  /**
   * The problem's teams solved (full marks, where the contest scores) and
   * tried on the public board, not counting a disqualified team.
   */
  problem?: { label: string; solved: number; tried: number; scored: boolean };
}

/** The problem a suggestion is about, if one. */
function problemOf(suggestion: Suggestion): string | null {
  const { reason } = suggestion;
  return 'problem' in reason ? reason.problem : null;
}

/** The facts around `suggestion` on `board`, only what the board shows. */
export function contextOf(
  suggestion: Suggestion,
  board: BoardFeed | null,
): SuggestionContext {
  const context: SuggestionContext = {};
  if (!board) return context;
  const rows = countedRows(board);
  const scored = isScored(board);
  const team = suggestionTeam(suggestion);
  const index =
    team === null ? -1 : rows.findIndex((row) => row.user_id === team);
  const row = rows[index];
  if (row) {
    const place = placeOf(row);
    if (place !== undefined) context.rank = place;
    const above = rows[index - 1];
    // Without totals the rows stand in no order of merit.
    if (above && !hidesTotals(board)) {
      context.above = {
        name: above.display_name,
        gap: gapTo(row, above, scored),
      };
    }
  }
  const label = problemOf(suggestion);
  const j = board.problems.findIndex((p) => p.label === label);
  const problem = board.problems[j];
  if (problem && !board.problem_results_hidden) {
    let solved = 0;
    let tried = 0;
    for (const each of rows) {
      const cell = each.cells[j];
      if (!cell || cell.status === 'untried') continue;
      tried += 1;
      if (cell.status === 'solved') solved += 1;
    }
    context.problem = { label: problem.label, solved, tried, scored };
  }
  return context;
}

import type { StandingsEntry, StandingsResponse } from './types';

/**
 * The board a participant sees during a freeze: the board every viewer
 * shares, which shows each team's frozen-window results as pending, with the
 * participant's own row replaced by `own`, their row with their own results.
 * The rank stays the shared board's (ranks come from results before the
 * freeze only), and a cell keeps the shared board's first-solve mark, which
 * only a solve before the freeze earns.
 */
export function withOwnRow(
  board: StandingsResponse,
  own: StandingsEntry | undefined,
): StandingsResponse {
  if (!own) return board;
  return {
    ...board,
    rows: board.rows.map((row) => {
      if (row.user_id !== own.user_id) return row;
      const problems = Object.fromEntries(
        Object.entries(own.problems).map(([label, cell]) => {
          const shared = row.problems[label];
          return [
            label,
            shared?.first_solve && cell.solved
              ? { ...cell, first_solve: true }
              : cell,
          ];
        }),
      );
      return {
        ...row,
        solved: own.solved,
        penalty: own.penalty,
        problems,
      };
    }),
  };
}

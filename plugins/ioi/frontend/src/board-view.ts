import type { ScoreboardResponse } from './types';

/** The parts of a board that decide what its header says. */
type BoardState = Pick<
  ScoreboardResponse,
  | 'phase'
  | 'live'
  | 'feedback_level'
  | 'scoreboard_visibility'
  | 'full_board'
  | 'rankings'
>;

/**
 * The key of the line naming the contest's stage. An ended contest's board is
 * final only once nothing it counts is still being judged (`live`).
 */
export function phaseKey({
  phase,
  live,
}: Pick<BoardState, 'phase' | 'live'>): string {
  switch (phase) {
    case 'before':
      return 'ioi.scoreboard.phase.before';
    case 'during':
      return 'ioi.scoreboard.phase.during';
    case 'after':
      return live
        ? 'ioi.scoreboard.phase.judging'
        : 'ioi.scoreboard.phase.after';
    default:
      return phase satisfies never;
  }
}

/**
 * The key of the line saying whose scores a running contest's board shows
 * this viewer; none for staff reading the board contestants may not.
 */
export function audienceKey(board: BoardState): string | null {
  if (board.phase !== 'during') return null;
  // At `none` a contestant reads no score, their own included; staff do.
  if (
    board.feedback_level === 'none' &&
    board.rankings.every((row) => row.total_score === undefined)
  ) {
    return 'ioi.scoreboard.scoresWithheld';
  }
  if (!board.full_board) return 'ioi.scoreboard.ownScoresOnly';
  return board.scoreboard_visibility === 'all_contest_viewers'
    ? 'ioi.scoreboard.fullLiveVisible'
    : null;
}

/**
 * Whether a row wears a medal: a top-three rank with points to it. Before
 * anyone scores, the whole board shares rank 1.
 */
export function hasMedal(
  rank: number | null,
  totalScore: number | undefined,
): rank is number {
  return rank !== null && rank <= 3 && (totalScore ?? 0) > 0;
}

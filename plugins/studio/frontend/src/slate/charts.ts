// What a slate's chart blocks draw, counted from the public board alone, so
// a chart shows no more than the board does: under a freeze, a try the
// board holds back counts nowhere.

import type { BoardCell, BoardFeed } from '../feed/types.ts';

/** One problem's bar: teams by where the board shows them. */
export interface ProblemBar {
  id: number;
  label: string;
  /** Teams with the problem solved (a full score, where the contest scores). */
  solved: number;
  /** Teams with a score below full. */
  partial: number;
  /** Teams with any shown result: the three kinds together. */
  tried: number;
}

/** A cell with a result the board shows: solved, scored or rejected. A try
    the board holds back, or one still being judged, is not one. */
const shown = (cell: BoardCell): boolean =>
  cell.status === 'solved' ||
  cell.status === 'partial' ||
  cell.status === 'rejected' ||
  (cell.rejected ?? 0) > 0;

/**
 * Each problem's bar, in board order; null where the board lists only the
 * reader's own row, so the counts would not be the contest's.
 */
export function problemBars(board: BoardFeed): ProblemBar[] | null {
  if (!board.full) return null;
  return board.problems.map((problem, column) => {
    const bar = {
      id: problem.id,
      label: problem.label,
      solved: 0,
      partial: 0,
      tried: 0,
    };
    for (const row of board.rows) {
      const cell = row.cells[column];
      if (!cell || !shown(cell)) continue;
      bar.tried += 1;
      if (cell.status === 'solved') bar.solved += 1;
      if (cell.status === 'partial') bar.partial += 1;
    }
    return bar;
  });
}

/** Whether the board's problems are scored rather than solved. */
export const scored = (board: BoardFeed): boolean =>
  board.problems.some((problem) => problem.max_score !== undefined);

/** Problems solved across the contest by each minute, as steps. */
export interface SolveLine {
  /** `[minute, solved by then]`, minutes rising, from `[0, 0]`. */
  steps: [number, number][];
  total: number;
}

/**
 * Solves over contest time, from the minute the board gives each solve.
 * Null where the board cannot say: it lists only the reader's row, it
 * scores problems rather than solving them, or a solve carries no minute.
 */
export function solveLine(board: BoardFeed): SolveLine | null {
  if (!board.full || scored(board)) return null;
  const minutes: number[] = [];
  for (const row of board.rows) {
    for (const cell of row.cells) {
      if (cell.status !== 'solved') continue;
      if (cell.solved_minute === undefined) return null;
      minutes.push(cell.solved_minute);
    }
  }
  minutes.sort((a, b) => a - b);
  const steps: [number, number][] = [[0, 0]];
  minutes.forEach((minute, i) => {
    const last = steps[steps.length - 1]!;
    if (last[0] === minute) last[1] = i + 1;
    else steps.push([minute, i + 1]);
  });
  return { steps, total: minutes.length };
}

/** A round top for an axis from 0 to at least `value`, and its step, in
    about `parts` steps. */
export function niceScale(
  value: number,
  parts = 4,
): { top: number; step: number } {
  if (value <= 0) return { top: parts, step: 1 };
  const raw = value / parts;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step =
    [1, 2, 5, 10].map((m) => m * power).find((s) => s >= raw) ?? 10 * power;
  return { top: Math.ceil(value / step) * step, step };
}

/** Teams by their total score, in bands of equal width from 0. */
export interface ScoreSpread {
  /** Each band's teams, lowest band first. */
  teams: number[];
  /** The width of a band; band `i` holds scores from `i * step` up to, and
      for the last band including, `(i + 1) * step`. */
  step: number;
  top: number;
}

/**
 * How a scored contest's teams spread over the scores, from each row's
 * total on the public board, over the most a team can score (or the best
 * total where a problem gives no maximum). Null where the board lists only
 * the reader's row, or solves problems rather than scoring them.
 */
export function scoreSpread(board: BoardFeed): ScoreSpread | null {
  if (!board.full || !scored(board) || board.rows.length === 0) return null;
  const maxima = board.problems.map((problem) => problem.max_score);
  const best = Math.max(0, ...board.rows.map((row) => row.score ?? 0));
  const most = maxima.every((m) => m !== undefined)
    ? Math.max(
        best,
        maxima.reduce<number>((sum, m) => sum + (m ?? 0), 0),
      )
    : best;
  const { top, step } = niceScale(most, 10);
  const teams = Array.from({ length: Math.max(1, top / step) }, () => 0);
  for (const row of board.rows) {
    const band = Math.min(
      teams.length - 1,
      Math.floor(Math.max(0, row.score ?? 0) / step),
    );
    teams[band]! += 1;
  }
  return { teams, step, top };
}

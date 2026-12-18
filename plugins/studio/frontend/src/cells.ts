import type { BoardCell, FeedRun } from './feed/types.ts';

/** How a cell draws: its fill (a class of styles.css) and its sign. */
export interface CellLook {
  kind: 'first' | 'ok' | 'part' | 'no' | 'wait';
  sign: string;
}

/** Rows the board shows at once. A row is 64 px, as tall as a phone
    still reads; 13 fill the frame below the head (1080 less the 48 px safe
    margins, the 48 px head, the 64 px bar and a 24 px gap over it). */
export const BOARD_ROWS = 13;

export const MINUS = '−';

/** A score as the broadcast writes it: whole, else to one decimal. */
export function scoreText(score: number): string {
  return Number.isInteger(score) ? String(score) : score.toFixed(1);
}

/**
 * A board cell as the broadcast draws it: `+` / `+N` solved after N
 * rejected tries, `−N` rejected, `?N` N tries whose result is held back,
 * a score where the contest scores problems; `null` for a problem never
 * tried. A held cell shows only its held tries: the tries rejected before
 * the hold are the team card's to show.
 */
export function boardCell(cell: BoardCell): CellLook | null {
  const rejected = cell.rejected ?? 0;
  switch (cell.status) {
    case 'untried':
      return null;
    case 'solved':
      return {
        kind: cell.first_solve ? 'first' : 'ok',
        sign:
          cell.score !== undefined
            ? scoreText(cell.score)
            : rejected > 0
              ? `+${rejected}`
              : '+',
      };
    case 'partial':
      return { kind: 'part', sign: scoreText(cell.score ?? 0) };
    case 'rejected':
      return {
        kind: 'no',
        sign:
          cell.score !== undefined
            ? scoreText(cell.score)
            : `${MINUS}${rejected}`,
      };
    case 'pending':
      return { kind: 'wait', sign: `?${cell.pending ?? 0}` };
    default:
      return cell.status satisfies never;
  }
}

/** What the ticker says of a run: its fill and the key it reads. */
export interface RunLook {
  kind: 'first' | 'ok' | 'no' | 'wait' | 'judging' | 'part';
  /** A key under `studio.screen.run.`. */
  says: string;
  /** A score to show in place of a label. */
  score?: string;
}

const VERDICTS: Record<string, string> = {
  WrongAnswer: 'wrongAnswer',
  TimeLimitExceeded: 'timeLimit',
  MemoryLimitExceeded: 'memoryLimit',
  RuntimeError: 'runtimeError',
  CompileError: 'compileError',
};

/**
 * A run as the ticker shows it. While the feed holds results back a pending
 * run says only that it was submitted; otherwise it is being judged.
 */
export function runLook(run: FeedRun, heldBack: boolean): RunLook {
  if (run.status === 'pending') {
    return heldBack
      ? { kind: 'wait', says: 'submitted' }
      : { kind: 'judging', says: 'judging' };
  }
  if (run.first_solve) return { kind: 'first', says: 'firstSolve' };
  if (run.score !== undefined) {
    return {
      kind: run.accepted ? 'ok' : run.score > 0 ? 'part' : 'no',
      says: 'scored',
      score: scoreText(run.score),
    };
  }
  if (run.accepted) return { kind: 'ok', says: 'accepted' };
  return {
    kind: 'no',
    says: (run.verdict && VERDICTS[run.verdict]) ?? 'rejected',
  };
}

/**
 * The board's grid columns. `repeat(0, …)` is invalid CSS and would drop
 * the whole template, so a contest with no problems yet gets none.
 */
export function boardColumns(
  scored: boolean,
  problems: number,
  cellPx: number,
): string {
  const fixed = scored
    ? '88px minmax(0, 1fr) 144px'
    : '88px minmax(0, 1fr) 56px 88px';
  return problems > 0 ? `${fixed} repeat(${problems}, ${cellPx}px)` : fixed;
}

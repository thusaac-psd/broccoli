// The order the console's moves go out in, kept apart from React so it
// unit-tests.
import type { Shot, Show } from '../feed/types.ts';

/** A move the console makes on the show. */
export type Move =
  | { kind: 'preview'; shot: Shot }
  | { kind: 'take' }
  | { kind: 'undo' }
  | { kind: 'hold'; held: boolean }
  | { kind: 'pin'; run: number | null }
  | { kind: 'update-slate'; slate: number }
  | { kind: 'auto-on' }
  | { kind: 'auto-off' }
  | { kind: 'auto-pause'; paused: boolean }
  | { kind: 'chat-preview'; msgId: string }
  | { kind: 'chat-off' };

/** A move's outcome: the show after it, or `unknown` when the answer was lost. */
export type Moved = { show: Show } | { unknown: true };

/**
 * A move that never went out: the move it `needs` failed, or one ahead of
 * it `stalled` until it was cut.
 */
export interface Dropped {
  dropped: 'needs' | 'stalled';
}

/** How long a move waits for its answer before it counts as unknown. */
export const MOVE_TIMEOUT_MS = 5_000;

export interface QueueOptions {
  move: (version: number, mv: Move, signal: AbortSignal) => Promise<Moved>;
  /** The newest show the console has read. */
  latest: () => Show | null;
  /** Hears every show a move answers. */
  onShow: (show: Show) => void;
}

/**
 * Runs moves one at a time, in the order asked, each on the newest show the
 * console knows: the feed's read (`latest`) or the answer to the move before
 * it, which a move queued behind it must build on before React renders it.
 * Two quick presses never race each other to the server. A move that needs
 * an earlier one to have gone through is given that one's outcome as
 * `needs`: it keeps its place in the order, and is dropped when `needs` is
 * false.
 *
 * A move not answered within `MOVE_TIMEOUT_MS` is cut and `unknown`, and
 * the moves pressed behind it are dropped: made once the server is back,
 * they would air in a burst the director no longer means. A move the server
 * itself answers `unknown` holds nothing up: those behind it go.
 */
export function createMoveQueue(options: () => QueueOptions) {
  let tail: Promise<unknown> = Promise.resolve();
  let answered: Show | null = null;
  /** How many moves were cut: one pressed before the last cut is late. */
  let cuts = 0;

  const send = async (mv: Move): Promise<Moved> => {
    const { move, latest } = options();
    const read = latest();
    const show =
      read && answered && answered.version > read.version
        ? answered
        : (read ?? answered);
    if (!show) throw new Error('no show');
    const cut = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<Moved>((resolve) => {
      timer = setTimeout(() => {
        cuts += 1;
        resolve({ unknown: true });
        cut.abort();
      }, MOVE_TIMEOUT_MS);
    });
    try {
      return await Promise.race([move(show.version, mv, cut.signal), late]);
    } finally {
      clearTimeout(timer);
    }
  };

  return (mv: Move, needs?: Promise<boolean>): Promise<Moved | Dropped> => {
    const cutsBefore = cuts;
    const run = async (): Promise<Moved | Dropped> => {
      if (needs && !(await needs)) return { dropped: 'needs' };
      if (cutsBefore !== cuts) return { dropped: 'stalled' };
      const moved = await send(mv);
      if ('show' in moved) {
        answered = moved.show;
        options().onShow(moved.show);
      }
      return moved;
    };
    const next = tail.then(run, run);
    tail = next.catch(() => undefined);
    return next;
  };
}

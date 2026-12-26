// Auto as the console shows it. The server makes every cut when the
// director's suggestions are posted (`auto.rs`); a console only turns Auto
// on or off and pins the shot on air. Kept apart from React so it
// unit-tests.
import { LIMITS } from '../contract.gen.ts';
import type { Show } from '../feed/types.ts';
import type { SuggestionsState } from '../suggestions/suggestions.ts';

/**
 * What Auto is doing: cutting (`on`), or why it is not. It waits for
 * suggestions, while the frame is held, for a quiet time after a move by
 * hand, or because the shot on air is one it never leaves (`scene`).
 */
export type AutoState =
  | { state: 'off' | 'pinned' | 'suggestions' | 'held' | 'scene' | 'on' }
  | { state: 'quiet'; leftMs: number };

/** The scenes Auto may cut away from: `AUTO_FROM` in `show.rs`, pinned by
    its test. */
export const AUTO_FROM: readonly string[] = ['board', 'team', 'first-solve'];

/**
 * Auto's state on `show` at `nowMs` (the server's clock), by the rule and in
 * the order the server decides whether it may move (`auto_waits` in
 * `show.rs`), with the director's list as this console reads it: Auto moves
 * only as a list is posted, so it waits while the list has stopped or never
 * came. The server turns it off after a minute of that.
 */
export function autoState(
  show: Show | null,
  suggestions: SuggestionsState | null,
  nowMs: number,
): AutoState {
  const auto = show?.auto;
  if (!show || !auto?.driver) return { state: 'off' };
  if (auto.paused) return { state: 'pinned' };
  if (suggestions?.state !== 'live') return { state: 'suggestions' };
  if (show.held) return { state: 'held' };
  if (!AUTO_FROM.includes(show.program.scene)) return { state: 'scene' };
  const leftMs =
    (show.manual_at_ms ?? -Infinity) + LIMITS.MANUAL_QUIET_MS - nowMs;
  if (leftMs > 0) return { state: 'quiet', leftMs };
  return { state: 'on' };
}

/** How long the console shows Auto's last cut or return, and why it
    stopped. */
export const NOTE_SHOWN_MS = 60_000;
export const OFF_SHOWN_MS = 120_000;

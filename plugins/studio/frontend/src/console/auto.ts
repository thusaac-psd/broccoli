// Auto as the console shows it. The server makes every cut when the
// director's suggestions are posted (`auto.rs`); a console only turns Auto
// on or off and pins the shot on air. Kept apart from React so it
// unit-tests.
import type { Show } from '../feed/types.ts';
import type { SuggestionsState } from '../suggestions/suggestions.ts';

/** What Auto is doing, in a word. */
export type AutoState = 'off' | 'pinned' | 'waiting' | 'on';

/**
 * Auto's state on `show`, with the director's list as this console reads
 * it: Auto moves only as a list is posted, so it waits while the list has
 * stopped or never came. The server turns it off after a minute of that.
 */
export function autoState(
  show: Show | null,
  suggestions: SuggestionsState | null,
): AutoState {
  const auto = show?.auto;
  if (!auto?.driver) return 'off';
  if (auto.paused) return 'pinned';
  return suggestions?.state === 'live' ? 'on' : 'waiting';
}

/** How long the console shows Auto's last cut or return, and why it
    stopped. */
export const NOTE_SHOWN_MS = 60_000;
export const OFF_SHOWN_MS = 120_000;

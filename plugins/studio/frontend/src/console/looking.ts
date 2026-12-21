// What a console hovers and picks on its feed wall, told to studio so those
// teams' full feeds warm before a cut: the hover only once it has dwelt,
// and both said again while they hold, as studio forgets a word it stops
// hearing.

import { useEffect, useRef } from 'react';

import type { Looking } from './api.ts';

/** How long a pointer rests on a tile before its team counts as hovered,
    so a sweep across the wall warms nobody. */
export const HOVER_DWELL_MS = 300;
/** How often the word is said again while it holds, until studio says. */
export const REPEAT_MS = 10_000;

/**
 * Tells studio, through `say`, that this console hovers `hovered` and picks
 * `selected`: at once on each change, again every `repeat_secs` studio
 * answers while either holds, and once more when both end. Says nothing
 * while `on` is false (on-demand feeds off), or after studio answers off.
 */
export function useLooking(
  say: (hovered: number | null, selected: number | null) => Promise<Looking>,
  hovered: number | null,
  selected: number | null,
  on: boolean,
) {
  const sayRef = useRef(say);
  sayRef.current = say;
  // Whether the last word named a team, so a clear is said once.
  const named = useRef(false);
  useEffect(() => {
    if (!on) return;
    const holds = hovered !== null || selected !== null;
    if (!holds && !named.current) return;
    named.current = holds;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tell = async () => {
      let every = REPEAT_MS;
      try {
        const answer = await sayRef.current(hovered, selected);
        if (!answer.on) return;
        every = answer.repeat_secs * 1000;
      } catch {
        // A word lost is said again at the next repeat.
      }
      if (!stopped && holds) timer = setTimeout(() => void tell(), every);
    };
    void tell();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [hovered, selected, on]);
}

/**
 * The team a pointer rests on, once it has rested `HOVER_DWELL_MS`: `enter`
 * and `leave` from the tiles, the hovered team through `set`.
 */
export function dwell(set: (team: number | null) => void) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return {
    enter(team: number) {
      clearTimeout(timer);
      timer = setTimeout(() => set(team), HOVER_DWELL_MS);
    },
    leave() {
      clearTimeout(timer);
      set(null);
    },
    stop() {
      clearTimeout(timer);
    },
  };
}

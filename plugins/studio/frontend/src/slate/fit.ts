// Text fitting for slates: a block's text starts at its role's size and
// shrinks until it fits the block, never below a floor; what still does not
// fit at the floor ends with an ellipsis. Pure, so the search is tested
// apart from layout.

import type { Role } from './model.ts';

/** The slate's sizes, smallest first, in pixels of a 1080p frame: the
    overlay's own type sizes (`tokens.css`), then two larger steps a display
    reaches when stepped up, for a full-frame clock or headline. */
export const SCALE = [28, 36, 48, 72, 144, 216, 288] as const;

/** Each role's place on [`SCALE`]. */
const ROLE_STEP: Record<Role, number> = {
  small: 0,
  body: 1,
  kicker: 2,
  title: 3,
  display: 4,
};

/** No text shrinks below this: the overlay's smallest size, the floor for
    Han text read on a phone. */
export const FLOOR = SCALE[0];

/** The line height every slate text sets, as a multiple of its size. */
export const LEADING = 1.2;

/** The size a role sets at, up to two steps up or down when asked, never
    past either end of the scale. */
export function roleSize(role: Role, step: number = 0): number {
  const by = Math.max(-2, Math.min(2, Math.trunc(step)));
  const at = Math.min(SCALE.length - 1, Math.max(0, ROLE_STEP[role] + by));
  return SCALE[at];
}

/** What a fitted text sets at. */
export interface Fitted {
  size: number;
  /** Lines shown before the ellipsis, when the text is cut; null when the
      whole text fits. */
  clamp: number | null;
}

/**
 * The largest whole size from `start` down to `floor` at which `fits`
 * answers true, found in a few measurements; at the floor with no fit, the
 * text is cut to the lines a block `height` px tall holds.
 */
export function fitText(
  fits: (size: number) => boolean,
  start: number,
  height: number,
  floor: number = FLOOR,
): Fitted {
  const top = Math.max(start, floor);
  if (fits(top)) return { size: top, clamp: null };
  let lo = floor;
  let hi = top;
  if (!fits(lo)) {
    return {
      size: floor,
      clamp: Math.max(1, Math.floor(height / (floor * LEADING))),
    };
  }
  // lo fits and hi does not: the largest fitting size is in [lo, hi).
  while (hi - lo > 1) {
    const mid = Math.floor((lo + hi) / 2);
    if (fits(mid)) lo = mid;
    else hi = mid;
  }
  return { size: lo, clamp: null };
}

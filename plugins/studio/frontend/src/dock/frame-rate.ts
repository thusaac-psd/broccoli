// Whether OBS draws the overlay at the rate its motion is planned for. At
// half of it a climbing board moves a whole row between frames and looks to
// stand still, so the dock says so instead of leaving the board to look
// stalled.

import { FRAME_RATE } from '../scenes/flight.ts';

/** The lowest rate that counts as full: 59.94 is 60 to the eye. */
export const FULL_FPS = FRAME_RATE - 1;

/** A browser source's own rate setting, as `GetInputSettings` gives it. */
export interface SourceRate {
  inputName: string;
  url: string;
  /** Set only when the source keeps a rate of its own. */
  fps_custom?: unknown;
  fps?: unknown;
}

/** A Broccoli page in OBS drawn under the full rate. */
export interface SlowSource {
  inputName: string;
  fps: number;
}

/** OBS's own default for a browser source that keeps its own rate. */
const BROWSER_DEFAULT_FPS = 30;

/**
 * The browser sources showing a Broccoli screen page that keep a rate of
 * their own under the full rate. One without its own rate draws at OBS's.
 */
export function slowSources(inputs: readonly SourceRate[]): SlowSource[] {
  const slow: SlowSource[] = [];
  for (const input of inputs) {
    let url: URL;
    try {
      url = new URL(input.url);
    } catch {
      continue;
    }
    if (!url.pathname.startsWith('/screen/')) continue;
    if (input.fps_custom !== true) continue;
    const fps = typeof input.fps === 'number' ? input.fps : BROWSER_DEFAULT_FPS;
    if (fps < FULL_FPS) slow.push({ inputName: input.inputName, fps });
  }
  return slow;
}

/** Frames a second from OBS's `fpsNumerator` and `fpsDenominator`. */
export function obsFps(numerator: number, denominator: number): number {
  return denominator > 0 ? numerator / denominator : 0;
}

/** A rate as shown: 29.97, 30, 60. */
export const fpsShown = (fps: number) => String(Math.round(fps * 100) / 100);

/** What Operations is told, or null when everything draws at full rate. */
export function frameRateSummary(
  canvasFps: number | null,
  slow: readonly SlowSource[],
): string | null {
  const parts: string[] = [];
  if (canvasFps !== null && canvasFps < FULL_FPS) {
    parts.push(`OBS ${fpsShown(canvasFps)} fps`);
  }
  for (const source of slow) {
    parts.push(`${source.inputName} ${fpsShown(source.fps)} fps`);
  }
  // Operations reads issues in English, as the other OBS ones.
  const listed = new Intl.ListFormat('en', { type: 'conjunction' });
  return parts.length > 0
    ? `Drawn under ${FRAME_RATE} fps: ${listed.format(parts)}`
    : null;
}

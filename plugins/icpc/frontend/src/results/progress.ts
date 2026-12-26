// Where a presentation stands and how it was set up, remembered in this
// browser so a reload or an accidental exit resumes it. The settings are the
// contest's, whatever its board does. The spot belongs to the ceremony it was
// reached in: a board that changed (a rejudge, a moved freeze) starts afresh.

import type { Medals, Spot } from './board.ts';

export interface PresentationSettings {
  medals: Medals;
  honourFirstSolves: boolean;
  /** How many places at the top are revealed live; the rest at once. */
  startAt: number;
}

export interface Progress {
  /** The ceremony `spot` was reached in (`boardFingerprint`). */
  fingerprint: string;
  /** The point of the ceremony last shown. */
  spot: Spot;
  options: PresentationSettings;
}

const key = (contestId: number) => `icpc-results-presentation:${contestId}`;

export function loadProgress(contestId: number): Progress | null {
  try {
    const raw = localStorage.getItem(key(contestId));
    return raw ? (JSON.parse(raw) as Progress) : null;
  } catch {
    // Storage may be unavailable (a private window); start afresh.
    return null;
  }
}

/** Where `progress` stands in the ceremony named `fingerprint`. */
export function spotIn(progress: Progress | null, fingerprint: string): Spot {
  return progress?.fingerprint === fingerprint
    ? progress.spot
    : { at: 'start' };
}

export function saveProgress(contestId: number, progress: Progress) {
  try {
    localStorage.setItem(key(contestId), JSON.stringify(progress));
  } catch {
    // Storage may be unavailable or full; the presentation goes on.
  }
}

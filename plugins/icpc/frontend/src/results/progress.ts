// Where a presentation stands, remembered in this browser so a reload or an
// accidental exit resumes it. Keyed by the contest and the ceremony it was
// for: a board that changed (a rejudge, a moved freeze) starts afresh.

import type { Medals } from './board.ts';

export interface PresentationSettings {
  medals: Medals;
  honourFirstSolves: boolean;
  /** How many places at the top are revealed live; the rest at once. */
  startAt: number;
}

export interface Progress {
  fingerprint: string;
  /** The beat last shown (-1: the frozen board). */
  beat: number;
  options: PresentationSettings;
}

const key = (contestId: number) => `icpc-results-presentation:${contestId}`;

export function loadProgress(
  contestId: number,
  fingerprint: string,
): Progress | null {
  try {
    const raw = localStorage.getItem(key(contestId));
    if (!raw) return null;
    const progress = JSON.parse(raw) as Progress;
    return progress.fingerprint === fingerprint ? progress : null;
  } catch {
    // Storage may be unavailable (a private window); start afresh.
    return null;
  }
}

export function saveProgress(contestId: number, progress: Progress) {
  try {
    localStorage.setItem(key(contestId), JSON.stringify(progress));
  } catch {
    // Storage may be unavailable or full; the presentation goes on.
  }
}

// The team timeline: one mark per run along the contest's time, as the team
// card draws it. Drawn from the run feed only, so a held run is a held mark
// at its submit time and tells nothing more.

import { type RunLook, runLook } from './cells.ts';
import type { FeedRun } from './feed/types.ts';

/** The timeline strip's width inside the 480 px card, its padding taken. */
export const TIMELINE_WIDTH = 448;
/** One mark's width. */
export const MARK_WIDTH = 6;

export interface Mark {
  id: number;
  /** Left edge, px from the strip's start. */
  x: number;
  kind: RunLook['kind'];
}

/**
 * Where each of `runs` sits on a strip `width` wide for a contest
 * `lengthSeconds` long, oldest first so a later run draws over an earlier
 * one at the same moment. A run past either end sits at that end.
 */
export function timelineMarks(
  runs: readonly FeedRun[],
  heldBack: boolean,
  lengthSeconds: number,
  width = TIMELINE_WIDTH,
): Mark[] {
  const span = Math.max(1, lengthSeconds);
  const room = Math.max(0, width - MARK_WIDTH);
  return [...runs]
    .sort((a, b) => a.contest_seconds - b.contest_seconds || a.id - b.id)
    .map((run) => ({
      id: run.id,
      x: Math.round(
        (Math.min(span, Math.max(0, run.contest_seconds)) / span) * room,
      ),
      kind: runLook(run, heldBack).kind,
    }));
}

/** Where the freeze starts on the strip, if the board holds results. */
export function freezeAt(
  holdsFromSeconds: number | undefined,
  lengthSeconds: number,
  width = TIMELINE_WIDTH,
): number | null {
  if (holdsFromSeconds === undefined || lengthSeconds <= 0) return null;
  return Math.round(
    (Math.min(lengthSeconds, Math.max(0, holdsFromSeconds)) / lengthSeconds) *
      width,
  );
}

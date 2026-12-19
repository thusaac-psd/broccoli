import { useRef } from 'react';

import type { ActivityFeed } from './types.ts';
import type { Source } from './use-screen-feed.ts';

/** A team is marked once it has read as at work this long. */
export const MARK_ON_MS = 20_000;
/** And stays marked this long after it stops. */
export const MARK_OFF_MS = 20_000;
/** A list older than this is no list: a team on it is not known to be at
    work now, so its mark goes as if it had stopped. */
export const LIST_FRESH_MS = 30_000;

/** One team's run of reads, at work or not. */
interface Run {
  /** At work in the latest read. */
  working: boolean;
  /** When the current run began. */
  since: number;
  /** Marked when the run began: a team that stops keeps its mark for
      MARK_OFF_MS, one never marked has none to keep. */
  markedBefore: boolean;
}

export type Runs = ReadonlyMap<number, Run>;

/** Whether `run` is marked at `now`. */
function marked(run: Run, now: number): boolean {
  return run.working
    ? run.markedBefore || now - run.since >= MARK_ON_MS
    : run.markedBefore && now - run.since < MARK_OFF_MS;
}

/**
 * The runs after a read at `at` that lists `working` (null when there is no
 * fresh list): a team listed starts or keeps a run at work; one not listed
 * starts or keeps a run not at work, and is dropped once it has nothing
 * left to show.
 */
export function nextRuns(
  runs: Runs,
  working: ReadonlySet<number> | null,
  at: number,
): Runs {
  const next = new Map<number, Run>();
  const teams = new Set([...runs.keys(), ...(working ?? [])]);
  for (const team of teams) {
    const run = runs.get(team);
    const now = working?.has(team) ?? false;
    if (run && run.working === now) {
      if (now || marked(run, at)) next.set(team, run);
      continue;
    }
    const markedBefore = run ? marked(run, at) : false;
    if (now || markedBefore) {
      next.set(team, { working: now, since: at, markedBefore });
    }
  }
  return next;
}

/** The teams marked at `now`. */
export function markedTeams(runs: Runs, now: number): Set<number> {
  const teams = new Set<number>();
  for (const [team, run] of runs) if (marked(run, now)) teams.add(team);
  return teams;
}

/**
 * The teams to mark as at work, from the activity read: a team is marked
 * once it has been listed for MARK_ON_MS, and keeps its mark for
 * MARK_OFF_MS after it leaves the list, so the mark never flickers. A read
 * that has not succeeded for LIST_FRESH_MS counts as an empty list. The
 * marks are read at each draw: a screen that draws on a clock sees them
 * come and go on time.
 */
export function useWorkingMarks(
  source: Source<ActivityFeed>,
): ReadonlySet<number> {
  const runs = useRef<{ okAt: number | null; checked: number; runs: Runs }>({
    okAt: null,
    checked: 0,
    runs: new Map(),
  });
  const at = performance.now();
  const kept = runs.current;
  const fresh =
    source.okAt !== null && source.data && at - source.okAt < LIST_FRESH_MS;
  if (fresh && source.okAt !== kept.okAt) {
    runs.current = {
      okAt: source.okAt,
      checked: source.okAt!,
      runs: nextRuns(kept.runs, new Set(source.data!.working), source.okAt!),
    };
  } else if (!fresh && kept.runs.size > 0 && at - kept.checked >= 1_000) {
    runs.current = {
      ...kept,
      checked: at,
      runs: nextRuns(kept.runs, null, at),
    };
  }
  // Read against the clock at each draw, so a mark comes and goes on time
  // between reads.
  return markedTeams(runs.current.runs, at);
}

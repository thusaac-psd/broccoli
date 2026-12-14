// The run ticker's queue: which runs stay on screen, and for how long. A run
// stays a while after each change it shows (submitted, then judged), longer
// when it is a first solve, and longest while it is still being judged, so a
// result is seen before a burst of other runs pushes it off. The rules are the
// same for every contest: a run that solves its problem, or that raises its
// team's best score on it, is a good one; a first solve is the best one.

import type { FeedRun, RunFeed } from './types.ts';

/** The ticker's rules, in one place. */
export const QUEUE = {
  /** Rows on screen. */
  rows: 8,
  /** Of them, the most that may be runs still being judged. */
  judging: 4,
  /** How long a judged run stays after its result shows. */
  judgedMs: 60_000,
  /** How long a first solve stays after its result shows. */
  firstMs: 120_000,
  /** The longest a run stays while it is still being judged. */
  judgingMs: 300_000,
} as const;

/** What a run on the ticker shows now, which decides how long it stays. */
export type QueueKind = 'judging' | 'judged' | 'good' | 'first';

export interface QueueEntry {
  run: FeedRun;
  kind: QueueKind;
  /** Server time, epoch milliseconds, when it began to show what it shows. */
  since: number;
}

export interface Queue {
  /** Whether a feed has been read: the first one seeds the ticker. */
  ready: boolean;
  entries: QueueEntry[];
  /** What each run of the feed was last seen showing, so a change is news. */
  seen: Map<number, string>;
  /** Each team's best score on each problem, judged runs only. */
  best: Map<string, number>;
}

export function emptyQueue(): Queue {
  return { ready: false, entries: [], seen: new Map(), best: new Map() };
}

/** What the run shows, as a key that changes when its result does. */
function showing(run: FeedRun, heldBack: boolean): string {
  if (run.status === 'pending') return heldBack ? 'held' : 'pending';
  return `judged:${run.accepted ?? ''}:${run.verdict ?? ''}:${run.score ?? ''}:${run.first_solve ?? ''}`;
}

const bestKey = (run: FeedRun) => `${run.user_id}:${run.problem_id}`;

function kindOf(
  run: FeedRun,
  heldBack: boolean,
  best: number | undefined,
): QueueKind {
  // A run held back by a frozen board says only that it was made: it stays
  // as a judged run does, not as one still being judged.
  if (run.status === 'pending') return heldBack ? 'judged' : 'judging';
  if (run.first_solve && (run.accepted ?? true)) return 'first';
  if (run.accepted) return 'good';
  if (
    run.accepted === undefined &&
    run.score !== undefined &&
    run.score > (best ?? 0)
  ) {
    return 'good';
  }
  return 'judged';
}

function dwell(kind: QueueKind): number {
  switch (kind) {
    case 'judging':
      return QUEUE.judgingMs;
    case 'first':
      return QUEUE.firstMs;
    case 'good':
    case 'judged':
      return QUEUE.judgedMs;
    default:
      return kind satisfies never;
  }
}

/** Which run leaves first when the rows are full: a plain result before a
    good one, before one still being judged; the oldest first among them. A
    first solve and the pinned run are never pushed off. */
const EVICTION: Record<QueueKind, number | null> = {
  judged: 0,
  good: 1,
  judging: 2,
  first: null,
};

/**
 * The queue after reading `feed` at `now`, with `pinned` the run the
 * director keeps on screen, if any. Pure, so the rules test at contest pace.
 */
export function advance(
  queue: Queue,
  feed: RunFeed | null,
  now: number,
  pinned: number | null,
): Queue {
  const seen = new Map(queue.seen);
  const best = new Map(queue.best);
  let entries = queue.entries.slice();
  let ready = queue.ready;

  if (feed) {
    const heldBack = feed.held_back;
    // Oldest first, so a team's best score grows in the order it was made.
    const runs = [...feed.runs].sort(
      (a, b) => a.contest_seconds - b.contest_seconds || a.id - b.id,
    );
    if (!ready) {
      // The first read shows the latest runs as they stand: none of them
      // is news, so each starts its stay now.
      for (const run of runs) {
        seen.set(run.id, showing(run, heldBack));
        if (run.status === 'judged' && run.score !== undefined) {
          best.set(
            bestKey(run),
            Math.max(best.get(bestKey(run)) ?? 0, run.score),
          );
        }
      }
      entries = runs
        .slice(-QUEUE.rows)
        .map((run) => ({ run, kind: kindOf(run, heldBack, 0), since: now }));
      ready = true;
    } else {
      for (const run of runs) {
        const now_ = showing(run, heldBack);
        const had = seen.get(run.id);
        const at = entries.findIndex((entry) => entry.run.id === run.id);
        const previousBest = best.get(bestKey(run));
        if (run.status === 'judged' && run.score !== undefined) {
          best.set(bestKey(run), Math.max(previousBest ?? 0, run.score));
        }
        if (had === now_) {
          // Nothing new; a run on screen keeps the copy it has.
          if (at >= 0) entries[at] = { ...entries[at]!, run };
          continue;
        }
        const kind = kindOf(run, heldBack, previousBest);
        const judging = entries.filter((e) => e.kind === 'judging').length;
        if (at < 0 && kind === 'judging' && judging >= QUEUE.judging) {
          // Too many runs are being judged: this one waits for its result,
          // which is news again. Its change is not marked seen.
          continue;
        }
        seen.set(run.id, now_);
        const entry = { run, kind, since: now };
        if (at >= 0) entries[at] = entry;
        else entries.push(entry);
      }
    }
    // A run that left the feed never comes back to it.
    const inFeed = new Set(feed.runs.map((run) => run.id));
    for (const id of seen.keys()) if (!inFeed.has(id)) seen.delete(id);
  }

  if (pinned !== null && !entries.some((e) => e.run.id === pinned)) {
    const run = feed?.runs.find((r) => r.id === pinned);
    if (run) {
      entries.push({
        run,
        kind: kindOf(run, feed?.held_back ?? false, undefined),
        since: now,
      });
    }
  }

  // A run leaves once its stay is over, unless it is pinned.
  entries = entries.filter(
    (e) => e.run.id === pinned || now < e.since + dwell(e.kind),
  );

  // Full rows push off the least worth keeping.
  while (entries.length > QUEUE.rows) {
    let out = -1;
    for (let i = 0; i < entries.length; i++) {
      const e = entries[i]!;
      const rank = EVICTION[e.kind];
      if (rank === null || e.run.id === pinned) continue;
      const o = out >= 0 ? entries[out]! : null;
      const oRank = o ? EVICTION[o.kind]! : Infinity;
      if (rank < oRank || (rank === oRank && o && e.since < o.since)) out = i;
    }
    if (out < 0) break;
    entries.splice(out, 1);
  }

  return { ready, entries, seen, best };
}

/** The runs to draw, newest first, at most the rows on screen. */
export function onScreen(queue: Queue): QueueEntry[] {
  return [...queue.entries]
    .sort(
      (a, b) =>
        b.run.contest_seconds - a.run.contest_seconds || b.run.id - a.run.id,
    )
    .slice(0, QUEUE.rows);
}
